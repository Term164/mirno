import type { Transport } from "@mirno/contracts";
import { bridgeAllowed, desktopRequired } from "./availability";
import { insideTauri } from "./shared";

export { observesConnection } from "./shared";
export type { ConnectionObserver, ConnectionState } from "./shared";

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
  throw desktopRequired();
}
