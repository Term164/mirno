import type { Connection, Dialect, ErrorCode, NextAction } from "@mirno/contracts";

export interface RunTarget {
  /** The tab's connection, or null when the project no longer has it. */
  connection: Connection | null;
  /** Set when the person removed the connection the tab used. */
  removed: { name: string; dialect: Dialect } | null;
  linkUp: boolean;
}

/** Why a query cannot run, in words for the person, with the code and the one step that helps. */
export interface RunBlock {
  message: string;
  code: ErrorCode;
  nextAction?: NextAction;
}

/**
 * What stops a person's query from running right now, or null when it can run. An account that can
 * do more than read is no reason: agents are refused then, and a person's query runs in a
 * transaction that cannot write.
 */
export function runBlock({ connection, removed, linkUp }: RunTarget): RunBlock | null {
  if (!linkUp) return { message: "The service is not reachable.", code: "DISCONNECTED" };
  if (!connection && removed) {
    return {
      message: `${removed.name} was removed. Copy the query to another connection to run it.`,
      code: "NOT_FOUND",
    };
  }
  if (!connection) {
    return { message: "This tab's connection is no longer in the project.", code: "NOT_FOUND" };
  }
  const { status, name } = connection;
  if (status.kind === "disconnected") {
    return { message: `${name} is disconnected.`, code: "DISCONNECTED", nextAction: "reconnect" };
  }
  if (status.kind === "connecting") {
    return { message: `${name} is connecting.`, code: "DISCONNECTED" };
  }
  if (status.kind === "failed") {
    return {
      message: `${name} could not connect. ${status.error.message}`,
      code: "CONNECTION_FAILED",
      nextAction: "reconnect",
    };
  }
  return null;
}
