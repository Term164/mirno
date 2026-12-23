import type { SetupTransport } from "@mirno/contracts";
import { desktopRequired, insideTauri } from "./shared";

/** The setup window's transport: the host's `setup_request` command, or the bridge's setup socket. */
export async function createSetupTransport(): Promise<SetupTransport> {
  if (insideTauri()) {
    const { createTauriSetupTransport } = await import("./setup-tauri");
    return createTauriSetupTransport();
  }
  if (import.meta.env.DEV) {
    const { createBridgeSetupTransport } = await import("./setup-bridge");
    return createBridgeSetupTransport();
  }
  throw desktopRequired();
}
