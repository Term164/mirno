import type { SetupOutcome, SetupRequest, SetupResponseEnvelope } from "@mirno/contracts";
import { setupEnvelopeFor, type SetupTransport } from "../setup/client";

export interface SetupBridgeSettings {
  url: string;
  token: string;
  /** Replaces the browser WebSocket in tests. */
  socket?: new (url: string) => WebSocket;
  reconnectDelaysMs?: readonly number[];
  connectTimeoutMs?: number;
}

const DEFAULT_RECONNECT_DELAYS_MS = [250, 500, 1000, 2000, 4000] as const;
const DEFAULT_CONNECT_TIMEOUT_MS = 5000;

type Inbound = { type: "ready" } | { type: "setupResponse"; envelope: SetupResponseEnvelope };

function disconnected(message: string): SetupOutcome {
  return { kind: "error", error: { code: "DISCONNECTED", message } };
}

/**
 * Development only. Carries setup envelopes to `mirno-bridge` over a WebSocket that asked for the
 * `setup` surface. That socket can send `setupRequest` and nothing else: no ordinary request, no
 * subscription, no events. The token travels in the first message, never in the URL.
 *
 * If the link drops, every request still waiting is answered with `DISCONNECTED`. Requests are
 * never replayed, because a save may have run.
 */
export class BridgeSetupTransport implements SetupTransport {
  readonly #settings: SetupBridgeSettings;
  readonly #pending = new Map<string, (outcome: SetupOutcome) => void>();
  readonly #links = new Set<(connected: boolean) => void>();
  #socket: WebSocket | null = null;
  #connected = false;
  #attempt = 0;
  #retry: ReturnType<typeof setTimeout> | null = null;
  #closed = false;
  #first: { resolve(): void; reject(error: Error): void } | null = null;

  constructor(settings: SetupBridgeSettings) {
    this.#settings = settings;
  }

  /** Resolves when the first connection is ready, rejects if it cannot be made. */
  connect(): Promise<void> {
    return new Promise((resolve, reject) => {
      this.#first = { resolve, reject };
      this.#open();
    });
  }

  onLink(listener: (connected: boolean) => void): () => void {
    this.#links.add(listener);
    listener(this.#connected);
    return () => {
      this.#links.delete(listener);
    };
  }

  close(): void {
    this.#closed = true;
    if (this.#retry) clearTimeout(this.#retry);
    this.#socket?.close(1000);
  }

  async send(request: SetupRequest): Promise<SetupOutcome> {
    const socket = this.#socket;
    if (!this.#connected || !socket) {
      return disconnected("The development bridge is not connected. Reconnecting.");
    }
    const envelope = setupEnvelopeFor(request);
    return new Promise<SetupOutcome>((resolve) => {
      this.#pending.set(envelope.requestId, resolve);
      try {
        socket.send(JSON.stringify({ type: "setupRequest", envelope }));
      } catch {
        this.#pending.delete(envelope.requestId);
        resolve(disconnected("The development bridge is not connected."));
      }
    });
  }

  #setConnected(connected: boolean): void {
    if (this.#connected === connected) return;
    this.#connected = connected;
    for (const listener of [...this.#links]) listener(connected);
  }

  #open(): void {
    if (this.#closed) return;
    const Socket = this.#settings.socket ?? WebSocket;
    const socket = new Socket(this.#settings.url);
    this.#socket = socket;
    const timeout = setTimeout(
      () => socket.close(),
      this.#settings.connectTimeoutMs ?? DEFAULT_CONNECT_TIMEOUT_MS,
    );

    socket.onopen = () => {
      socket.send(JSON.stringify({ type: "hello", token: this.#settings.token, surface: "setup" }));
    };
    socket.onmessage = (message) => {
      if (typeof message.data !== "string") return;
      let inbound: Inbound;
      try {
        inbound = JSON.parse(message.data) as Inbound;
      } catch {
        return;
      }
      if (inbound.type === "ready") {
        clearTimeout(timeout);
        this.#attempt = 0;
        this.#setConnected(true);
        this.#first?.resolve();
        this.#first = null;
      } else if (inbound.type === "setupResponse") {
        const resolve = this.#pending.get(inbound.envelope.requestId);
        if (resolve) {
          this.#pending.delete(inbound.envelope.requestId);
          resolve(inbound.envelope.outcome);
        }
      }
    };
    socket.onclose = () => {
      clearTimeout(timeout);
      if (this.#socket !== socket) return;
      this.#socket = null;
      this.#setConnected(false);
      for (const [id, resolve] of this.#pending) {
        this.#pending.delete(id);
        resolve(disconnected("The development bridge disconnected. Ask again to retry."));
      }
      if (this.#first) {
        this.#first.reject(
          new Error("Could not connect to the development bridge. Start it with `pnpm dev:web`."),
        );
        this.#first = null;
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

export async function createBridgeSetupTransport(): Promise<SetupTransport> {
  const url = import.meta.env.VITE_MIRNO_BRIDGE_URL;
  const token = import.meta.env.VITE_MIRNO_BRIDGE_TOKEN;
  if (!url || !token) {
    throw new Error("The development bridge is not configured. Start the app with `pnpm dev:web`.");
  }
  const transport = new BridgeSetupTransport({ url, token });
  await transport.connect();
  return transport;
}
