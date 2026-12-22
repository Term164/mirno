import type { SetupOutcome, SetupRequest, SetupResponseEnvelope } from "@mirno/contracts";
import { setupEnvelopeFor, type SetupTransport } from "../setup/client";
import { invokeHost } from "./host";

/** The setup window's only command is `setup_request`. */
export function createTauriSetupTransport(): SetupTransport {
  return {
    send(request: SetupRequest): Promise<SetupOutcome> {
      return invokeHost<SetupResponseEnvelope>("setup_request", setupEnvelopeFor(request));
    },
  };
}
