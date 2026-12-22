import {
  assertNever,
  type Outcome,
  type Request,
  type ResponseEnvelope,
  type ServiceEvent,
  type Transport,
} from "@mirno/contracts";
import { SocketLink, bridgeSettingsFromEnv, type LinkSettings } from "./socket-link";
import {
  envelopeFor,
  errorOutcome,
  Listeners,
  type ConnectionObserver,
  type ConnectionState,
} from "./shared";

export type BridgeSettings = Omit<LinkSettings, "surface">;

type Inbound =
  | { type: "ready" }
  | { type: "subscribed" }
  | { type: "response"; envelope: ResponseEnvelope }
  | { type: "event"; event: ServiceEvent };

/**
 * Development only. Carries envelopes to `mirno-bridge` over a WebSocket.
 *
 * If the link drops, every request still waiting is answered with a `DISCONNECTED` error. Requests
 * are never replayed: a request may have run, so the caller decides whether to ask again.
 */
export class BridgeTransport implements Transport, ConnectionObserver {
  readonly #link: SocketLink<Inbound>;
  readonly #listeners = new Listeners();
  readonly #pending = new Map<string, (outcome: Outcome) => void>();
  #subscribed = false;
  #ack: Array<() => void> = [];

  constructor(settings: BridgeSettings) {
    this.#link = new SocketLink<Inbound>(settings, {
      message: (inbound) => this.#receive(inbound),
      // A new link starts without a subscription, so ask for it again. Requests are not resent.
      ready: () => {
        if (this.#subscribed) void this.#requestSubscription();
      },
      closed: () => {
        for (const [id, resolve] of this.#pending) {
          this.#pending.delete(id);
          resolve(
            errorOutcome(
              "DISCONNECTED",
              "The development bridge disconnected. Ask again to retry.",
            ),
          );
        }
        for (const done of this.#ack.splice(0)) done();
      },
    });
  }

  get state(): ConnectionState {
    return this.#link.state;
  }

  onState(listener: (state: ConnectionState) => void): () => void {
    return this.#link.onState(listener);
  }

  /** Resolves when the first connection is ready, rejects if it cannot be made. */
  connect(): Promise<void> {
    return this.#link.connect();
  }

  close(): void {
    this.#link.close();
  }

  async send(request: Request): Promise<Outcome> {
    if (this.#link.state !== "connected") {
      return errorOutcome("DISCONNECTED", "The development bridge is not connected. Reconnecting.");
    }
    const envelope = envelopeFor(request);
    return new Promise<Outcome>((resolve) => {
      this.#pending.set(envelope.requestId, resolve);
      if (!this.#link.send({ type: "request", envelope })) {
        this.#pending.delete(envelope.requestId);
        resolve(errorOutcome("DISCONNECTED", "The development bridge is not connected."));
      }
    });
  }

  async subscribe(listener: (event: ServiceEvent) => void): Promise<() => void> {
    if (!this.#subscribed) {
      this.#subscribed = true;
      await this.#requestSubscription();
    }
    return this.#listeners.add(listener);
  }

  #requestSubscription(): Promise<void> {
    if (this.#link.state !== "connected") return Promise.resolve();
    return new Promise((resolve) => {
      this.#ack.push(resolve);
      this.#link.send({ type: "subscribe" });
    });
  }

  #receive(inbound: Inbound): void {
    switch (inbound.type) {
      case "ready":
        break;
      case "subscribed":
        this.#ack.shift()?.();
        break;
      case "response": {
        const resolve = this.#pending.get(inbound.envelope.requestId);
        if (resolve) {
          this.#pending.delete(inbound.envelope.requestId);
          resolve(inbound.envelope.outcome);
        }
        break;
      }
      case "event":
        this.#listeners.emit(inbound.event);
        break;
      default:
        assertNever(inbound, "bridge message");
    }
  }
}

export async function createBridgeTransport(): Promise<Transport> {
  const transport = new BridgeTransport(bridgeSettingsFromEnv());
  await transport.connect();
  return transport;
}
