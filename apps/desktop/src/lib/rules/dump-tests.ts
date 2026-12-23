import { isStrictEnvironment, type Connection, type Proposal } from "@mirno/contracts";
import { isReviewable } from "./proposal-state";

/** The production dumps a change can be tried on now. The service checks the same again. */
export function dumpsFor(
  proposal: Proposal,
  connection: Connection,
  others: readonly Connection[],
): Connection[] {
  const canBeTested =
    proposal.reverts === null &&
    proposal.target.revision === connection.revision &&
    isStrictEnvironment(connection.environment) &&
    isReviewable(proposal.state);
  if (!canBeTested) return [];
  return others.filter(
    (other) =>
      other.environment === "productionDump" &&
      other.projectId === connection.projectId &&
      other.dialect === connection.dialect,
  );
}

/** The tests of a change that a person did not discard, newest first. */
export function testsOf(proposal: Proposal, all: readonly Proposal[]): Proposal[] {
  return all
    .filter((p) => p.testOf?.proposalId === proposal.id && p.state.kind !== "discarded")
    .sort((a, b) => Date.parse(b.createdAt) - Date.parse(a.createdAt));
}
