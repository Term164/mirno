import type { Connection, Dialect } from "@mirno/contracts";

export interface RunTarget {
  /** The tab's connection, or null when the project no longer has it. */
  connection: Connection | null;
  /** Set when the person removed the connection the tab used. */
  removed: { name: string; dialect: Dialect } | null;
  linkUp: boolean;
}

/** Why a query cannot run right now, in words for the person, or null when it can. */
export function runBlockReason({ connection, removed, linkUp }: RunTarget): string | null {
  if (!connection && removed) {
    return `${removed.name} was removed. Copy the query to another connection to run it.`;
  }
  if (!connection) return "This tab's connection is no longer in the project.";
  const { status, name } = connection;
  if (status.kind === "disconnected") return `${name} is disconnected.`;
  if (status.kind === "connecting") return `${name} is connecting.`;
  if (status.kind === "failed") return `${name} could not connect. ${status.error.message}`;
  if (connection.capabilities.safeReads.kind === "disabled") {
    return connection.capabilities.safeReads.reason;
  }
  if (!linkUp) return "The service is not reachable.";
  return null;
}
