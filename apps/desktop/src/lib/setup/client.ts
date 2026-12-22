import {
  MirnoError,
  PROTOCOL_VERSION,
  type SetupOutcome,
  type SetupRequest,
  type SetupRequestEnvelope,
  type SetupResponse,
} from "@mirno/contracts";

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

export function setupEnvelopeFor(request: SetupRequest): SetupRequestEnvelope {
  return { protocol: PROTOCOL_VERSION, requestId: crypto.randomUUID(), request };
}

/** Typed wrapper that turns an error outcome into a `MirnoError`. */
export class SetupClient {
  readonly #transport: SetupTransport;

  constructor(transport: SetupTransport) {
    this.#transport = transport;
  }

  get transport(): SetupTransport {
    return this.#transport;
  }

  async request<K extends SetupRequestKind>(
    request: SetupRequestOf<K>,
  ): Promise<SetupResponseOf<K>> {
    const outcome = await this.#transport.send(request);
    if (outcome.kind === "error") throw new MirnoError(outcome.error);
    if (outcome.response.kind !== request.kind) {
      throw new MirnoError({
        code: "INTERNAL",
        message: `The service answered ${request.kind} with ${outcome.response.kind}.`,
      });
    }
    return outcome.response as SetupResponseOf<K>;
  }
}
