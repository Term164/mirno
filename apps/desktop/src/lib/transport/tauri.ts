import { Channel, invoke } from "@tauri-apps/api/core";
import type { Outcome, Request, ResponseEnvelope, ServiceEvent, Transport } from "@mirno/contracts";
import { envelopeFor, errorOutcome, Listeners, toServiceError } from "./shared";

/**
 * Talks to the native host through its two commands, `request` and `subscribe`.
 *
 * A command that rejects means the host cannot serve, for example because startup failed. The
 * rejection is a `ServiceError` with code `APP_NOT_RUNNING` and a readable message, and `send`
 * returns it as an error outcome so the interface can show it in place of the app.
 */
export function createTauriTransport(): Transport {
  const listeners = new Listeners();
  let subscription: Promise<void> | null = null;

  return {
    async send(request: Request): Promise<Outcome> {
      const envelope = envelopeFor(request);
      try {
        const answer = await invoke<ResponseEnvelope>("request", { envelope });
        if (answer.requestId !== envelope.requestId) {
          return errorOutcome("INTERNAL", "The service answered a different request.");
        }
        return answer.outcome;
      } catch (error) {
        return { kind: "error", error: toServiceError(error) };
      }
    },

    async subscribe(listener: (event: ServiceEvent) => void): Promise<() => void> {
      // The host forwards to one channel, so the first call opens it and later calls share it.
      subscription ??= (async () => {
        const channel = new Channel<ServiceEvent>();
        channel.onmessage = (event) => listeners.emit(event);
        await invoke("subscribe", { channel });
      })();
      try {
        await subscription;
      } catch (error) {
        subscription = null;
        throw toServiceError(error);
      }
      return listeners.add(listener);
    },
  };
}
