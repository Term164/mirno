import {
  assertNever,
  envelopeOf,
  type SetupOutcome,
  type SetupRequest,
  type SetupResponseEnvelope,
  type SetupTransport,
} from "@mirno/contracts";
import { PendingRequests } from "./pending";
import { errorOutcome } from "./shared";
import { SocketLink, bridgeSettingsFromEnv, type LinkSettings } from "./socket-link";

export type SetupBridgeSettings = Omit<LinkSettings, "surface">;

type Inbound = { type: "ready" } | { type: "setupResponse"; envelope: SetupResponseEnvelope };

const disconnected = (message: string): SetupOutcome => errorOutcome("DISCONNECTED", message);

/**
 * Development only. Carries setup envelopes to `mirno-bridge` over a WebSocket that asked for the
 * `setup` surface. That socket can send `setupRequest` and nothing else: no ordinary request, no
 * subscription, no events.
 *
 * If the link drops, every request still waiting is answered with `DISCONNECTED`. Requests are
 * never replayed, because a save may have run.
 */
export class BridgeSetupTransport implements SetupTransport {
  readonly #link: SocketLink<Inbound>;
  readonly #pending = new PendingRequests<SetupOutcome>();

  constructor(settings: SetupBridgeSettings) {
    this.#link = new SocketLink<Inbound>(
      { ...settings, surface: "setup" },
      {
        message: (inbound) => this.#receive(inbound),
        ready: () => undefined,
        closed: () => {
          this.#pending.failAll(
            disconnected("The development bridge disconnected. Ask again to retry."),
          );
        },
      },
    );
  }

  /** Resolves when the first connection is ready, rejects if it cannot be made. */
  connect(): Promise<void> {
    return this.#link.connect();
  }

  onLink(listener: (connected: boolean) => void): () => void {
    return this.#link.onState((state) => listener(state === "connected"));
  }

  close(): void {
    this.#link.close();
  }

  async send(request: SetupRequest): Promise<SetupOutcome> {
    if (this.#link.state !== "connected") {
      return disconnected("The development bridge is not connected. Reconnecting.");
    }
    const envelope = envelopeOf(request);
    const answer = this.#pending.add(envelope.requestId);
    if (!this.#link.send({ type: "setupRequest", envelope })) {
      this.#pending.resolve(
        envelope.requestId,
        disconnected("The development bridge is not connected."),
      );
    }
    return answer;
  }

  #receive(inbound: Inbound): void {
    switch (inbound.type) {
      case "ready":
        break;
      case "setupResponse": {
        this.#pending.resolve(inbound.envelope.requestId, inbound.envelope.outcome);
        break;
      }
      default:
        assertNever(inbound, "setup bridge message");
    }
  }
}

export async function createBridgeSetupTransport(): Promise<SetupTransport> {
  const transport = new BridgeSetupTransport(bridgeSettingsFromEnv());
  await transport.connect();
  return transport;
}
