import { unknownKind, type ConnectionStatus } from "@mirno/contracts";
import type { ConnectionState } from "./transport";

/**
 * What the status bar says about the connection. While the service cannot be reached, the
 * database state is not known, so it is never reported as connected.
 */
export function statusBarConnection(
  link: ConnectionState,
  status: ConnectionStatus["kind"] | null,
): { text: string; warn: boolean } {
  if (link === "connecting") return { text: "Reaching the service", warn: true };
  if (link === "disconnected")
    return { text: "Service not reachable. Manual work stays open.", warn: true };
  switch (status) {
    case null:
      return { text: "No connection", warn: false };
    case "connected":
      return { text: "Connected", warn: false };
    case "connecting":
      return { text: "Connecting", warn: false };
    case "indexing":
      return { text: "Indexing", warn: false };
    case "disconnected":
      return { text: "Disconnected", warn: true };
    case "failed":
      return { text: "Connection failed", warn: true };
    default:
      return unknownKind(
        status,
        { text: "Connection state unknown", warn: true },
        "connection status",
      );
  }
}
