import type { SetupTransport } from "@mirno/contracts";
import { pickTransport } from "./shared";

/** The setup window's transport: the host's `setup_request` command, or the bridge's setup socket. */
export function createSetupTransport(): Promise<SetupTransport> {
  return pickTransport(
    () => import("./setup-tauri").then((m) => m.createTauriSetupTransport()),
    import.meta.env.DEV
      ? () => import("./setup-bridge").then((m) => m.createBridgeSetupTransport())
      : undefined,
  );
}
