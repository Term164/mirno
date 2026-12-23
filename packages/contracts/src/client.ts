import type { ErrorCode } from "./generated/ErrorCode";
import type { Outcome } from "./generated/Outcome";
import type { Request } from "./generated/Request";
import type { Response } from "./generated/Response";
import type { ReviewOutcome } from "./generated/ReviewOutcome";
import type { ReviewRequest } from "./generated/ReviewRequest";
import type { ReviewResponse } from "./generated/ReviewResponse";
import type { ServiceError } from "./generated/ServiceError";
import type { ServiceEvent } from "./generated/ServiceEvent";
import type { SetupOutcome } from "./generated/SetupOutcome";
import type { SetupRequest } from "./generated/SetupRequest";
import type { SetupResponse } from "./generated/SetupResponse";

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

export type SetupRequestKind = SetupRequest["kind"];
export type SetupRequestOf<K extends SetupRequestKind> = Extract<SetupRequest, { kind: K }>;
export type SetupResponseOf<K extends SetupRequestKind> = Extract<SetupResponse, { kind: K }>;

/**
 * Carries setup envelopes to the service. It has no ordinary request, no subscription and no
 * events, and the main window's transport has no setup request. The two never share a type.
 */
export interface SetupTransport {
  send(request: SetupRequest): Promise<SetupOutcome>;
  /** Present when the link can drop, so the window can say so and recover. */
  onLink?(listener: (connected: boolean) => void): () => void;
  /** Ends the link. */
  close?(): void;
}

export type ReviewRequestKind = ReviewRequest["kind"];
export type ReviewRequestOf<K extends ReviewRequestKind> = Extract<ReviewRequest, { kind: K }>;
export type ReviewResponseOf<K extends ReviewRequestKind> = Extract<ReviewResponse, { kind: K }>;

/**
 * Carries review envelopes to the service. Like setup it is a surface of its own: the main
 * window's transport has no review request, and this one has nothing else.
 */
export interface ReviewTransport {
  send(request: ReviewRequest): Promise<ReviewOutcome>;
  /** Present when the link can drop, so the window can say so and recover. */
  onLink?(listener: (connected: boolean) => void): () => void;
  /** Ends the link. */
  close?(): void;
}

/** The envelope every surface puts around a request: the protocol, a fresh id and the request. */
export function envelopeOf<R>(request: R): { protocol: number; requestId: string; request: R } {
  return { protocol: PROTOCOL_VERSION, requestId: crypto.randomUUID(), request };
}

type Answered<Response> =
  { kind: "ok"; response: Response } | { kind: "error"; error: ServiceError };

/**
 * Sends a request and returns the answer to it. An error outcome, or an answer to another kind
 * of request, throws a `MirnoError`.
 */
export async function requestOf<
  Request extends { kind: string },
  Response extends { kind: string },
>(send: (request: Request) => Promise<Answered<Response>>, request: Request): Promise<Response> {
  const outcome = await send(request);
  if (outcome.kind === "error") throw new MirnoError(outcome.error);
  if (outcome.response.kind !== request.kind) {
    throw new MirnoError({
      code: "INTERNAL",
      message: `The service answered ${request.kind} with ${outcome.response.kind}.`,
    });
  }
  return outcome.response;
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
    const response = await requestOf((r) => this.#transport.send(r), request as Request);
    return response as ResponseOf<K>;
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
  CHANGE_PASSWORD_NEEDED: true,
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
