import {
  PROTOCOL_VERSION,
  type ErrorCode,
  type Outcome,
  type Request,
  type RequestEnvelope,
  type ServiceEvent,
} from "@mirno/contracts";

export type ConnectionState = "connecting" | "connected" | "disconnected";

export interface ConnectionObserver {
  readonly state: ConnectionState;
  /** Calls the listener now and on every change. Returns a function that stops it. */
  onState(listener: (state: ConnectionState) => void): () => void;
}

/** True for transports that can lose their link, so the interface can show it and refetch. */
export function observesConnection<T extends object>(
  transport: T,
): transport is T & ConnectionObserver {
  return "onState" in transport && typeof transport.onState === "function";
}

export function envelopeFor(request: Request): RequestEnvelope {
  return { protocol: PROTOCOL_VERSION, requestId: crypto.randomUUID(), request };
}

export function errorOutcome(code: ErrorCode, message: string): Outcome {
  return { kind: "error", error: { code, message } };
}

/** Shares one host subscription between any number of listeners. */
export class Listeners {
  readonly #set = new Set<(event: ServiceEvent) => void>();

  add(listener: (event: ServiceEvent) => void): () => void {
    this.#set.add(listener);
    return () => {
      this.#set.delete(listener);
    };
  }

  emit(event: ServiceEvent): void {
    for (const listener of [...this.#set]) {
      try {
        listener(event);
      } catch (error) {
        console.error("An event listener failed.", error);
      }
    }
  }
}

/** True inside the Tauri webview. Works with `withGlobalTauri` off. */
export function insideTauri(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}
