import type { SetupOutcome, SetupRequest, SetupTransport } from "@mirno/contracts";
import { bridgeSettingsFromEnv } from "./socket-link";
import { SurfaceBridge, type SurfaceBridgeSettings } from "./surface-bridge";

/** Development only. The setup window's own socket to `mirno-bridge`. */
export class BridgeSetupTransport
  extends SurfaceBridge<SetupRequest, SetupOutcome>
  implements SetupTransport
{
  constructor(settings: SurfaceBridgeSettings) {
    super(settings, { surface: "setup", request: "setupRequest", response: "setupResponse" });
  }
}

export async function createBridgeSetupTransport(): Promise<SetupTransport> {
  const transport = new BridgeSetupTransport(bridgeSettingsFromEnv());
  await transport.connect();
  return transport;
}
