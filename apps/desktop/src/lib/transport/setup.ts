import type { SetupTransport } from "@mirno/contracts";
import { bridgeAllowed, desktopRequired } from "./availability";
import { insideTauri } from "./shared";

/** The setup window's transport: the host's `setup_request` command, or the bridge's setup socket. */
export async function createSetupTransport(): Promise<SetupTransport> {
  if (insideTauri()) {
    const { createTauriSetupTransport } = await import("./setup-tauri");
    return createTauriSetupTransport();
  }
  if (bridgeAllowed) {
    const { createBridgeSetupTransport } = await import("./setup-bridge");
    return createBridgeSetupTransport();
  }
  throw desktopRequired();
}
