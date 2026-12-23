import {
  envelopeOf,
  type SetupOutcome,
  type SetupRequest,
  type SetupResponseEnvelope,
  type SetupTransport,
} from "@mirno/contracts";
import { invokeHost } from "./host";

/** The setup window's only command is `setup_request`. */
export function createTauriSetupTransport(): SetupTransport {
  return {
    send(request: SetupRequest): Promise<SetupOutcome> {
      return invokeHost<SetupResponseEnvelope>("setup_request", envelopeOf(request));
    },
  };
}
