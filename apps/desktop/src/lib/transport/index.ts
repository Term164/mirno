import type { Transport } from "@mirno/contracts";
import { pickTransport } from "./shared";

export { observesConnection } from "./shared";
export type { ConnectionObserver, ConnectionState } from "./shared";

/** The main window's transport: the native host inside Tauri, otherwise the development bridge. */
export function createTransport(): Promise<Transport> {
  return pickTransport(
    () => import("./tauri").then((m) => m.createTauriTransport()),
    import.meta.env.DEV
      ? () => import("./bridge").then((m) => m.createBridgeTransport())
      : undefined,
  );
}
