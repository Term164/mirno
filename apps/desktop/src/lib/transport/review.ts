import type { ReviewTransport } from "@mirno/contracts";
import { pickTransport } from "./shared";

/** The review window's transport: the host's `review_request` command, or the bridge's review socket. */
export function createReviewTransport(): Promise<ReviewTransport> {
  return pickTransport(
    () => import("./review-tauri").then((m) => m.createTauriReviewTransport()),
    import.meta.env.DEV
      ? () => import("./review-bridge").then((m) => m.createBridgeReviewTransport())
      : undefined,
  );
}
