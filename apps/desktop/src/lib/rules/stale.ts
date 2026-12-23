import type { ConnectionStatus } from "@mirno/contracts";

/** Heading of the notice over rows that came from an earlier run. */
export function staleTitle(targetName: string, status: ConnectionStatus["kind"] | null): string {
  return `Stale. ${targetName} is ${status === "connecting" ? "reconnecting" : "not connected"}.`;
}
