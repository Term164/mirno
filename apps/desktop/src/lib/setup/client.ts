import {
  requestOf,
  type SetupRequestKind,
  type SetupRequestOf,
  type SetupResponseOf,
  type SetupTransport,
} from "@mirno/contracts";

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
    const response = await requestOf((r) => this.#transport.send(r), request);
    return response as SetupResponseOf<K>;
  }
}
