import {
  PROTOCOL_VERSION,
  type ErrorCode,
  type Outcome,
  type Request,
  type RequestEnvelope,
  type ServiceError,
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

const ERROR_CODES: ReadonlySet<string> = new Set<ErrorCode>([
  "UNSUPPORTED_PROTOCOL",
  "INVALID_REQUEST",
  "NOT_FOUND",
  "APP_NOT_RUNNING",
  "NOT_PAIRED",
  "PERMISSION_DENIED",
  "GRANT_REQUIRED",
  "GRANT_EXPIRED",
  "TARGET_CHANGED",
  "IDENTITY_MISMATCH",
  "DISCONNECTED",
  "CONNECTION_FAILED",
  "SQL_NOT_UNDERSTOOD",
  "SQL_NOT_READ_ONLY",
  "SQL_MULTIPLE_STATEMENTS",
  "SQL_FUNCTION_NOT_APPROVED",
  "MISSING_BINDING",
  "DATABASE_ERROR",
  "TIMED_OUT",
  "CANCELLED",
  "RESULT_EXPIRED",
  "CONSUMER_STALLED",
  "BUSY",
  "CAPABILITY_DISABLED",
  "PREVIEW_EXPIRED",
  "CONFLICT",
  "NAME_TAKEN",
  "PASSWORD_NEEDED",
  "PASSPHRASE_NEEDED",
  "OUTCOME_UNKNOWN",
  "PROVIDER_UNAVAILABLE",
  "SECURE_STORAGE_UNAVAILABLE",
  "INTERNAL",
]);

/** Turns whatever a rejected command or socket produced into a safe service error. */
export function toServiceError(value: unknown): ServiceError {
  if (typeof value === "object" && value !== null) {
    const { code, message } = value as { code?: unknown; message?: unknown };
    if (typeof code === "string" && ERROR_CODES.has(code) && typeof message === "string") {
      return value as ServiceError;
    }
  }
  return { code: "INTERNAL", message: "The app could not reach its service." };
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
