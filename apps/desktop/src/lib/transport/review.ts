import type { ReviewTransport } from "@mirno/contracts";
import { desktopRequired, insideTauri } from "./shared";

/** The review window's transport: the host's `review_request` command, or the bridge's review socket. */
export async function createReviewTransport(): Promise<ReviewTransport> {
  if (insideTauri()) {
    const { createTauriReviewTransport } = await import("./review-tauri");
    return createTauriReviewTransport();
  }
  if (import.meta.env.DEV) {
    const { createBridgeReviewTransport } = await import("./review-bridge");
    return createBridgeReviewTransport();
  }
  throw desktopRequired();
}
