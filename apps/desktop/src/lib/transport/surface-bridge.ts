import { envelopeOf, type ServiceError } from "@mirno/contracts";
import { PendingRequests } from "./pending";
import { errorOutcome } from "./shared";
import { SocketLink, type LinkSettings } from "./socket-link";

export type SurfaceBridgeSettings = Omit<LinkSettings, "surface">;

/** What one window's socket sends and receives. */
export interface SurfaceMessages {
  surface: NonNullable<LinkSettings["surface"]>;
  request: string;
  response: string;
}

type Inbound<Outcome> = { type: string; envelope: { requestId: string; outcome: Outcome } };

/**
 * Development only. Carries the envelopes of one window to `mirno-bridge` over a WebSocket that
 * asked for that window's surface. The socket can send that one kind of message and nothing else:
 * no ordinary request, no subscription, no events.
 *
 * If the link drops, every request still waiting is answered with `DISCONNECTED`. Requests are
 * never replayed, because one that saves or changes something may have run.
 */
export class SurfaceBridge<Request, Outcome extends { kind: string }> {
  readonly #link: SocketLink<Inbound<Outcome>>;
  readonly #pending = new PendingRequests<Outcome | { kind: "error"; error: ServiceError }>();
  readonly #messages: SurfaceMessages;

  constructor(settings: SurfaceBridgeSettings, messages: SurfaceMessages) {
    this.#messages = messages;
    this.#link = new SocketLink<Inbound<Outcome>>(
      { ...settings, surface: messages.surface },
      {
        message: ({ type, envelope }) => {
          if (type === messages.response)
            this.#pending.resolve(envelope.requestId, envelope.outcome);
        },
        ready: () => undefined,
        closed: () =>
          this.#pending.failAll(
            disconnected("The development bridge disconnected. Ask again to retry."),
          ),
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

  async send(request: Request): Promise<Outcome | { kind: "error"; error: ServiceError }> {
    if (this.#link.state !== "connected") {
      return disconnected("The development bridge is not connected. Reconnecting.");
    }
    const envelope = envelopeOf(request);
    const answer = this.#pending.add(envelope.requestId);
    if (!this.#link.send({ type: this.#messages.request, envelope })) {
      this.#pending.resolve(
        envelope.requestId,
        disconnected("The development bridge is not connected."),
      );
    }
    return answer;
  }
}

const disconnected = (message: string) => errorOutcome("DISCONNECTED", message);
