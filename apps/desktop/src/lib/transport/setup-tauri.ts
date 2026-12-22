import { invoke } from "@tauri-apps/api/core";
import type { SetupOutcome, SetupRequest, SetupResponseEnvelope } from "@mirno/contracts";
import { setupEnvelopeFor, type SetupTransport } from "../setup/client";
import { toServiceError } from "./shared";

/**
 * The setup window's only command is `setup_request`. A rejected command means the host cannot
 * serve, and it comes back as an error outcome with a readable message.
 */
export function createTauriSetupTransport(): SetupTransport {
  return {
    async send(request: SetupRequest): Promise<SetupOutcome> {
      const envelope = setupEnvelopeFor(request);
      try {
        const answer = await invoke<SetupResponseEnvelope>("setup_request", { envelope });
        if (answer.requestId !== envelope.requestId) {
          return {
            kind: "error",
            error: { code: "INTERNAL", message: "The service answered a different request." },
          };
        }
        return answer.outcome;
      } catch (error) {
        return { kind: "error", error: toServiceError(error) };
      }
    },
  };
}
