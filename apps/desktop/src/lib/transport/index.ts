import type { Transport } from "@mirno/contracts";
import { insideTauri } from "./shared";

export { observesConnection } from "./shared";
export type { ConnectionObserver, ConnectionState } from "./shared";

/**
 * The browser bridge is for development and the e2e build only. These conditions are replaced at
 * build time, so a production build drops the branch below and never emits the bridge code.
 */
const bridgeAllowed = import.meta.env.DEV || import.meta.env.MODE === "e2e";

/** Picks the native host inside Tauri, otherwise the development bridge when it is allowed. */
export async function createTransport(): Promise<Transport> {
  if (insideTauri()) {
    const { createTauriTransport } = await import("./tauri");
    return createTauriTransport();
  }
  if (bridgeAllowed) {
    const { createBridgeTransport } = await import("./bridge");
    return createBridgeTransport();
  }
  throw new Error("Mirno must run inside its desktop app.");
}
