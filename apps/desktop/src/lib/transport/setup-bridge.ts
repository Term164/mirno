import {
  assertNever,
  type SetupOutcome,
  type SetupRequest,
  type SetupResponseEnvelope,
} from "@mirno/contracts";
import { setupEnvelopeFor, type SetupTransport } from "../setup/client";
import { SocketLink, bridgeSettingsFromEnv, type LinkSettings } from "./socket-link";

export type SetupBridgeSettings = Omit<LinkSettings, "surface">;

type Inbound = { type: "ready" } | { type: "setupResponse"; envelope: SetupResponseEnvelope };

function disconnected(message: string): SetupOutcome {
  return { kind: "error", error: { code: "DISCONNECTED", message } };
}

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
  readonly #pending = new Map<string, (outcome: SetupOutcome) => void>();

  constructor(settings: SetupBridgeSettings) {
    this.#link = new SocketLink<Inbound>(
      { ...settings, surface: "setup" },
      {
        message: (inbound) => this.#receive(inbound),
        ready: () => undefined,
        closed: () => {
          for (const [id, resolve] of this.#pending) {
            this.#pending.delete(id);
            resolve(disconnected("The development bridge disconnected. Ask again to retry."));
          }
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
    const envelope = setupEnvelopeFor(request);
    return new Promise<SetupOutcome>((resolve) => {
      this.#pending.set(envelope.requestId, resolve);
      if (!this.#link.send({ type: "setupRequest", envelope })) {
        this.#pending.delete(envelope.requestId);
        resolve(disconnected("The development bridge is not connected."));
      }
    });
  }

  #receive(inbound: Inbound): void {
    switch (inbound.type) {
      case "ready":
        break;
      case "setupResponse": {
        const resolve = this.#pending.get(inbound.envelope.requestId);
        if (resolve) {
          this.#pending.delete(inbound.envelope.requestId);
          resolve(inbound.envelope.outcome);
        }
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
