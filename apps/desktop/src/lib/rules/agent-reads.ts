import type { Connection, Grant, ServiceError } from "@mirno/contracts";

/** What the service answers when an agent or a program is to use a connection closed to them. */
export function closedToAgents({ name }: Pick<Connection, "name">): ServiceError {
  return {
    code: "PERMISSION_DENIED",
    message: `Agents cannot use ${name}. A person can change that in the connection settings.`,
    nextAction: "openConnectionSettings",
  };
}

/**
 * Whether a grant stands for the person's choice to let agents read a connection without asking.
 * Taking such a grant back does nothing: the next question makes another.
 */
export function followsSetting(grant: Grant, connection: Connection | undefined | null): boolean {
  return grant.actor.kind === "agent" && connection?.agentReads === "withoutAsking";
}
