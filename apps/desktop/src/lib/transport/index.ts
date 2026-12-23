import type { Transport } from "@mirno/contracts";
import { desktopRequired, insideTauri } from "./shared";

export { observesConnection } from "./shared";
export type { ConnectionObserver, ConnectionState } from "./shared";

/**
 * Picks the native host inside Tauri, otherwise the development bridge. The condition for the bridge
 * stands here and not in a shared constant, because only then does a production build leave it out.
 */
export async function createTransport(): Promise<Transport> {
  if (insideTauri()) {
    const { createTauriTransport } = await import("./tauri");
    return createTauriTransport();
  }
  if (import.meta.env.DEV) {
    const { createBridgeTransport } = await import("./bridge");
    return createBridgeTransport();
  }
  throw desktopRequired();
}
