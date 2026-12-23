/**
 * Differences that stay on purpose. Each one names the path where the two services part and why.
 * The comparison fails when an entry no longer matches anything, so the list cannot go stale.
 */
export interface KnownDifference {
  /** A path from the comparison, or the start of one. */
  path: string;
  reason: string;
}

export const KNOWN_DIFFERENCES: readonly KnownDifference[] = [
  {
    path: "$.connections[].capabilities",
    reason:
      "The real service has not probed a connection before its first connect, so every capability is disabled with a reason. The in-memory sample starts connected so windows open ready to use.",
  },
  {
    path: "$.connections[].status.serverVersion",
    reason: "The in-memory sample starts connected, so its statuses carry a server version.",
  },
  {
    path: "$.connection.capabilities.transactionalWrites",
    reason:
      "This build of the real service has reviewed changes disabled. The in-memory service keeps them on so proposals can be shown.",
  },
  {
    path: "$.connection.capabilities.recovery",
    reason:
      "This build of the real service has reviewed changes disabled. The in-memory service keeps them on so proposals can be shown.",
  },
  {
    path: "$.providers[].program",
    reason:
      "The real service offers only the simulator here, which has no program. The in-memory sample shows agents that have one.",
  },
];

export function isKnown(path: string): KnownDifference | undefined {
  return KNOWN_DIFFERENCES.find((known) => path.startsWith(known.path));
}
