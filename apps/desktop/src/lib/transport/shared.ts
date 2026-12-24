import type { ErrorCode, Outcome, ServiceEvent } from "@mirno/contracts";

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

/** The error for a page that is neither inside the desktop app nor in development. */
export function desktopRequired(): Error {
  return new Error("Mirno must run inside its desktop app.");
}

/**
 * Picks the native host inside Tauri, otherwise the development bridge. A caller passes `bridge`
 * only when it tests `import.meta.env.DEV` itself, because only then does a production build leave
 * the bridge out.
 */
export async function pickTransport<T>(
  host: () => Promise<T>,
  bridge: (() => Promise<T>) | undefined,
): Promise<T> {
  if (insideTauri()) return host();
  if (bridge) return bridge();
  throw desktopRequired();
}

/** An error outcome, in the shape every surface's outcome type shares. */
export function errorOutcome(
  code: ErrorCode,
  message: string,
): Extract<Outcome, { kind: "error" }> {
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
