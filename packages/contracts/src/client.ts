import type { ErrorCode } from "./generated/ErrorCode";
import type { Outcome } from "./generated/Outcome";
import type { Request } from "./generated/Request";
import type { Response } from "./generated/Response";
import type { ServiceError } from "./generated/ServiceError";
import type { ServiceEvent } from "./generated/ServiceEvent";

export const PROTOCOL_VERSION = 1;

export type RequestKind = Request["kind"];
export type RequestOf<K extends RequestKind> = Extract<Request, { kind: K }>;
/** Every response variant shares its request's `kind`. */
export type ResponseOf<K extends RequestKind> = Extract<Response, { kind: K }>;

/** Carries envelopes to the service. The desktop uses Tauri; development uses the fixture bridge. */
export interface Transport {
  send(request: Request): Promise<Outcome>;
  /** Resolves once the service has accepted the subscription. Returns an unsubscribe function. */
  subscribe(listener: (event: ServiceEvent) => void): Promise<() => void>;
}

export class MirnoError extends Error {
  readonly detail: ServiceError;

  constructor(detail: ServiceError) {
    super(detail.message);
    this.name = "MirnoError";
    this.detail = detail;
  }
}

export class MirnoClient {
  readonly #transport: Transport;

  constructor(transport: Transport) {
    this.#transport = transport;
  }

  async request<K extends RequestKind>(request: RequestOf<K>): Promise<ResponseOf<K>> {
    const outcome = await this.#transport.send(request);
    if (outcome.kind === "error") throw new MirnoError(outcome.error);
    if (outcome.response.kind !== request.kind) {
      throw new MirnoError({
        code: "INTERNAL",
        message: `The service answered ${request.kind} with ${outcome.response.kind}.`,
      });
    }
    return outcome.response as ResponseOf<K>;
  }

  subscribe(listener: (event: ServiceEvent) => void): Promise<() => void> {
    return this.#transport.subscribe(listener);
  }
}

/** Every code the service can send. A new code fails the type check until it is listed here. */
const ERROR_CODES: Record<ErrorCode, true> = {
  UNSUPPORTED_PROTOCOL: true,
  INVALID_REQUEST: true,
  NOT_FOUND: true,
  APP_NOT_RUNNING: true,
  NOT_PAIRED: true,
  PERMISSION_DENIED: true,
  GRANT_REQUIRED: true,
  GRANT_EXPIRED: true,
  TARGET_CHANGED: true,
  IDENTITY_MISMATCH: true,
  DISCONNECTED: true,
  CONNECTION_FAILED: true,
  SQL_NOT_UNDERSTOOD: true,
  SQL_NOT_READ_ONLY: true,
  SQL_MULTIPLE_STATEMENTS: true,
  SQL_FUNCTION_NOT_APPROVED: true,
  MISSING_BINDING: true,
  DATABASE_ERROR: true,
  TIMED_OUT: true,
  CANCELLED: true,
  RESULT_EXPIRED: true,
  CONSUMER_STALLED: true,
  BUSY: true,
  CAPABILITY_DISABLED: true,
  PREVIEW_EXPIRED: true,
  CONFLICT: true,
  NAME_TAKEN: true,
  PASSWORD_NEEDED: true,
  PASSPHRASE_NEEDED: true,
  OUTCOME_UNKNOWN: true,
  PROVIDER_UNAVAILABLE: true,
  SECURE_STORAGE_UNAVAILABLE: true,
  INTERNAL: true,
};

function isErrorCode(value: string): value is ErrorCode {
  return Object.hasOwn(ERROR_CODES, value);
}

/**
 * The one place an unknown failure becomes an error that is safe to show. A `MirnoError` and a
 * rejection shaped like a service error keep their code and message. Anything else gets
 * `fallbackMessage`, never the text of the original, which may name paths or hosts.
 */
export function toServiceError(
  value: unknown,
  fallbackMessage = "Something went wrong in the app. Try again.",
): ServiceError {
  if (value instanceof MirnoError) return value.detail;
  if (typeof value === "object" && value !== null) {
    const { code, message } = value as { code?: unknown; message?: unknown };
    if (typeof code === "string" && isErrorCode(code) && typeof message === "string") {
      return value as ServiceError;
    }
  }
  return { code: "INTERNAL", message: fallbackMessage };
}
