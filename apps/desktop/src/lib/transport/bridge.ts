import type { Outcome, Request, ResponseEnvelope, ServiceEvent, Transport } from "@mirno/contracts";
import {
  envelopeFor,
  errorOutcome,
  Listeners,
  type ConnectionObserver,
  type ConnectionState,
} from "./shared";

export interface BridgeSettings {
  url: string;
  token: string;
  /** Replaces the browser WebSocket in tests. */
  socket?: new (url: string) => WebSocket;
  reconnectDelaysMs?: readonly number[];
  connectTimeoutMs?: number;
}

const DEFAULT_RECONNECT_DELAYS_MS = [250, 500, 1000, 2000, 4000] as const;
const DEFAULT_CONNECT_TIMEOUT_MS = 5000;

type Inbound =
  | { type: "ready" }
  | { type: "subscribed" }
  | { type: "response"; envelope: ResponseEnvelope }
  | { type: "event"; event: ServiceEvent };

interface Pending {
  resolve(outcome: Outcome): void;
}

/**
 * Development only. Carries envelopes to `mirno-bridge` over a WebSocket.
 *
 * The token travels in the first message, never in the URL. If the link drops, every request
 * still waiting is answered with a `DISCONNECTED` error. Requests are never replayed: a request
 * may have run, so the caller decides whether to ask again.
 */
export class BridgeTransport implements Transport, ConnectionObserver {
  readonly #settings: BridgeSettings;
  readonly #listeners = new Listeners();
  readonly #stateListeners = new Set<(state: ConnectionState) => void>();
  readonly #pending = new Map<string, Pending>();
  #socket: WebSocket | null = null;
  #state: ConnectionState = "disconnected";
  #subscribed = false;
  #attempt = 0;
  #retry: ReturnType<typeof setTimeout> | null = null;
  #closed = false;
  #firstConnection: { resolve(): void; reject(error: Error): void } | null = null;
  #ack: Array<() => void> = [];

  constructor(settings: BridgeSettings) {
    this.#settings = settings;
  }

  get state(): ConnectionState {
    return this.#state;
  }

  onState(listener: (state: ConnectionState) => void): () => void {
    this.#stateListeners.add(listener);
    listener(this.#state);
    return () => {
      this.#stateListeners.delete(listener);
    };
  }

  /** Resolves when the first connection is ready, rejects if it cannot be made. */
  connect(): Promise<void> {
    return new Promise((resolve, reject) => {
      this.#firstConnection = { resolve, reject };
      this.#open();
    });
  }

  close(): void {
    this.#closed = true;
    if (this.#retry) clearTimeout(this.#retry);
    this.#socket?.close(1000);
  }

  async send(request: Request): Promise<Outcome> {
    const socket = this.#socket;
    if (this.#state !== "connected" || !socket) {
      return errorOutcome("DISCONNECTED", "The development bridge is not connected. Reconnecting.");
    }
    const envelope = envelopeFor(request);
    return new Promise<Outcome>((resolve) => {
      this.#pending.set(envelope.requestId, { resolve });
      try {
        socket.send(JSON.stringify({ type: "request", envelope }));
      } catch {
        this.#pending.delete(envelope.requestId);
        resolve(errorOutcome("DISCONNECTED", "The development bridge is not connected."));
      }
    });
  }

  async subscribe(listener: (event: ServiceEvent) => void): Promise<() => void> {
    if (!this.#subscribed) {
      this.#subscribed = true;
      await this.#requestSubscription();
    }
    return this.#listeners.add(listener);
  }

  #requestSubscription(): Promise<void> {
    const socket = this.#socket;
    if (this.#state !== "connected" || !socket) return Promise.resolve();
    return new Promise((resolve) => {
      this.#ack.push(resolve);
      socket.send(JSON.stringify({ type: "subscribe" }));
    });
  }

  #setState(state: ConnectionState): void {
    if (this.#state === state) return;
    this.#state = state;
    for (const listener of [...this.#stateListeners]) listener(state);
  }

  #open(): void {
    if (this.#closed) return;
    this.#setState("connecting");
    const Socket = this.#settings.socket ?? WebSocket;
    const socket = new Socket(this.#settings.url);
    this.#socket = socket;
    const timeout = setTimeout(
      () => socket.close(),
      this.#settings.connectTimeoutMs ?? DEFAULT_CONNECT_TIMEOUT_MS,
    );

    socket.onopen = () => {
      socket.send(JSON.stringify({ type: "hello", token: this.#settings.token }));
    };
    socket.onmessage = (message) => {
      if (typeof message.data !== "string") return;
      let inbound: Inbound;
      try {
        inbound = JSON.parse(message.data) as Inbound;
      } catch {
        return;
      }
      switch (inbound.type) {
        case "ready":
          clearTimeout(timeout);
          this.#attempt = 0;
          this.#setState("connected");
          this.#firstConnection?.resolve();
          this.#firstConnection = null;
          // A new link starts without a subscription, so ask for it again. Requests are not resent.
          if (this.#subscribed) void this.#requestSubscription();
          break;
        case "subscribed":
          this.#ack.shift()?.();
          break;
        case "response": {
          const pending = this.#pending.get(inbound.envelope.requestId);
          if (pending) {
            this.#pending.delete(inbound.envelope.requestId);
            pending.resolve(inbound.envelope.outcome);
          }
          break;
        }
        case "event":
          this.#listeners.emit(inbound.event);
          break;
      }
    };
    socket.onclose = () => {
      clearTimeout(timeout);
      if (this.#socket !== socket) return;
      this.#socket = null;
      this.#setState("disconnected");
      for (const [id, pending] of this.#pending) {
        this.#pending.delete(id);
        pending.resolve(
          errorOutcome("DISCONNECTED", "The development bridge disconnected. Ask again to retry."),
        );
      }
      for (const done of this.#ack.splice(0)) done();
      if (this.#firstConnection) {
        this.#firstConnection.reject(
          new Error("Could not connect to the development bridge. Start it with `pnpm dev:web`."),
        );
        this.#firstConnection = null;
        return;
      }
      this.#scheduleReconnect();
    };
    socket.onerror = () => {
      // The close event follows and carries the handling.
    };
  }

  #scheduleReconnect(): void {
    if (this.#closed) return;
    const delays = this.#settings.reconnectDelaysMs ?? DEFAULT_RECONNECT_DELAYS_MS;
    const delay = delays[Math.min(this.#attempt, delays.length - 1)] ?? 1000;
    this.#attempt += 1;
    this.#retry = setTimeout(() => this.#open(), delay);
  }
}

export async function createBridgeTransport(): Promise<Transport> {
  const url = import.meta.env.VITE_MIRNO_BRIDGE_URL;
  const token = import.meta.env.VITE_MIRNO_BRIDGE_TOKEN;
  if (!url || !token) {
    throw new Error("The development bridge is not configured. Start the app with `pnpm dev:web`.");
  }
  const transport = new BridgeTransport({ url, token });
  await transport.connect();
  return transport;
}
