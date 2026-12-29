import type { ConnectionId, ConnectionStatus, Receipt } from "@mirno/contracts";

/** Heading of the notice over rows that came from an earlier run. */
export function staleTitle(targetName: string, status: ConnectionStatus["kind"] | null): string {
  return `Stale. ${targetName} is ${status === "connecting" ? "reconnecting" : "not connected"}.`;
}

/** When a new copy took the place of the database, if that was after the rows were read. */
export function replacedSince(
  replacedAt: string | undefined,
  readAt: string | null,
): string | null {
  if (replacedAt === undefined || readAt === null) return null;
  return Date.parse(replacedAt) > Date.parse(readAt) ? replacedAt : null;
}

/** A change that ran after some rows were read. */
export interface ChangeSince {
  title: string;
  rows: number;
  /** RFC 3339 time the change was committed. */
  at: string;
}

/**
 * The newest change that was committed on a connection after rows were read from it. The rows may
 * not show it, whichever table it was on, so the result says so and offers to read again.
 */
export function changeSince(
  receipts: readonly Receipt[],
  connectionId: ConnectionId,
  readAt: string | null,
): ChangeSince | null {
  const read = readAt === null ? Number.NaN : Date.parse(readAt);
  if (Number.isNaN(read)) return null;
  let newest: ChangeSince | null = null;
  for (const receipt of receipts) {
    if (receipt.state !== "committed" || receipt.committedAt === null) continue;
    if (receipt.target.connectionId !== connectionId) continue;
    const at = Date.parse(receipt.committedAt);
    if (Number.isNaN(at) || at <= read) continue;
    if (newest === null || at > Date.parse(newest.at))
      newest = { title: receipt.title, rows: receipt.rows, at: receipt.committedAt };
  }
  return newest;
}
