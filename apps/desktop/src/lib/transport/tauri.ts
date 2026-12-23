import { Channel, invoke } from "@tauri-apps/api/core";
import {
  envelopeOf,
  type Outcome,
  type Request,
  type ResponseEnvelope,
  type ServiceEvent,
  type Transport,
} from "@mirno/contracts";
import { hostError, invokeHost } from "./host";
import { Listeners } from "./shared";

/**
 * Talks to the native host through its two commands, `request` and `subscribe`. A command that
 * rejects is returned by `send` as an error outcome so the interface can show it in place of the app.
 */
export function createTauriTransport(): Transport {
  const listeners = new Listeners();
  let subscription: Promise<void> | null = null;

  return {
    send(request: Request): Promise<Outcome> {
      return invokeHost<ResponseEnvelope>("request", envelopeOf(request));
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
        throw hostError(error);
      }
      return listeners.add(listener);
    },
  };
}
