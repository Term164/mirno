import type { SetupTransport } from "../setup/client";
import { insideTauri } from "./shared";

/** Same rule as the main transport: the bridge exists only in development and the e2e build. */
const bridgeAllowed = import.meta.env.DEV || import.meta.env.MODE === "e2e";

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
  throw new Error("Mirno must run inside its desktop app.");
}
