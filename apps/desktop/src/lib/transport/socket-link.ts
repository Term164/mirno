import { defaults } from "@mirno/contracts";
import type { ConnectionState } from "./shared";

export interface LinkSettings {
  url: string;
  token: string;
  /** Names the surface in the hello message. The ordinary surface sends none. */
  surface?: "setup" | "review";
  /** Replaces the browser WebSocket in tests. */
  socket?: new (url: string) => WebSocket;
  reconnectDelaysMs?: readonly number[];
  connectTimeoutMs?: number;
}

export interface LinkHandlers<In> {
  /** Every message except `ready`, which the link keeps for itself. */
  message(inbound: In): void;
  /** The link is up, the first time and after every reconnect. */
  ready(): void;
  /** The link dropped. Requests that were waiting cannot be answered any more. */
  closed(): void;
}

const NOT_STARTED = "Could not connect to the development bridge. Start it with `pnpm dev:web`.";

/**
 * Development only. One WebSocket to `mirno-bridge` with the token sent in the first message,
 * never in the URL, and a reconnect schedule. What the messages mean belongs to the surface that
 * owns the link, so each surface types its own inbound messages and sends its own.
 */
export class SocketLink<In extends { type: string }> {
  readonly #settings: LinkSettings;
  readonly #handlers: LinkHandlers<In>;
  readonly #stateListeners = new Set<(state: ConnectionState) => void>();
  #socket: WebSocket | null = null;
  #state: ConnectionState = "disconnected";
  #attempt = 0;
  #retry: ReturnType<typeof setTimeout> | null = null;
  #closed = false;
  #first: { resolve(): void; reject(error: Error): void } | null = null;

  constructor(settings: LinkSettings, handlers: LinkHandlers<In>) {
    this.#settings = settings;
    this.#handlers = handlers;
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
      this.#first = { resolve, reject };
      this.#open();
    });
  }

  close(): void {
    this.#closed = true;
    if (this.#retry) clearTimeout(this.#retry);
    this.#socket?.close(1000);
  }

  /** False when the link is down or the socket refused the message. */
  send(message: object): boolean {
    const socket = this.#socket;
    if (this.#state !== "connected" || !socket) return false;
    try {
      socket.send(JSON.stringify(message));
      return true;
    } catch {
      return false;
    }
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
      this.#settings.connectTimeoutMs ?? defaults.transport.connectTimeoutMs,
    );

    socket.onopen = () => {
      const { token, surface } = this.#settings;
      socket.send(
        JSON.stringify(surface ? { type: "hello", token, surface } : { type: "hello", token }),
      );
    };
    socket.onmessage = (message) => {
      if (typeof message.data !== "string") return;
      let inbound: In;
      try {
        inbound = JSON.parse(message.data) as In;
      } catch {
        return;
      }
      if (inbound.type === "ready") {
        clearTimeout(timeout);
        this.#attempt = 0;
        this.#setState("connected");
        this.#first?.resolve();
        this.#first = null;
        this.#handlers.ready();
        return;
      }
      this.#handlers.message(inbound);
    };
    socket.onclose = () => {
      clearTimeout(timeout);
      if (this.#socket !== socket) return;
      this.#socket = null;
      this.#setState("disconnected");
      this.#handlers.closed();
      if (this.#first) {
        this.#first.reject(new Error(NOT_STARTED));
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
    const configured = this.#settings.reconnectDelaysMs ?? defaults.transport.reconnectDelaysMs;
    const delays = configured.length > 0 ? configured : defaults.transport.reconnectDelaysMs;
    const delay = delays[Math.min(this.#attempt, delays.length - 1)] ?? 0;
    this.#attempt += 1;
    this.#retry = setTimeout(() => this.#open(), delay);
  }
}

/** The settings every bridge surface reads from the environment `pnpm dev:web` sets. */
export function bridgeSettingsFromEnv(): { url: string; token: string } {
  const url = import.meta.env.VITE_MIRNO_BRIDGE_URL;
  const token = import.meta.env.VITE_MIRNO_BRIDGE_TOKEN;
  if (!url || !token) {
    throw new Error("The development bridge is not configured. Start the app with `pnpm dev:web`.");
  }
  return { url, token };
}
