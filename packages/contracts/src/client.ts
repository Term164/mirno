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
