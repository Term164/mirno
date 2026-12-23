import type { ReviewOutcome, ReviewRequest, ReviewTransport } from "@mirno/contracts";
import { bridgeSettingsFromEnv } from "./socket-link";
import { SurfaceBridge, type SurfaceBridgeSettings } from "./surface-bridge";

/** Development only. The review window's own socket to `mirno-bridge`. */
export class BridgeReviewTransport
  extends SurfaceBridge<ReviewRequest, ReviewOutcome>
  implements ReviewTransport
{
  constructor(settings: SurfaceBridgeSettings) {
    super(settings, { surface: "review", request: "reviewRequest", response: "reviewResponse" });
  }
}

export async function createBridgeReviewTransport(): Promise<ReviewTransport> {
  const transport = new BridgeReviewTransport(bridgeSettingsFromEnv());
  await transport.connect();
  return transport;
}
