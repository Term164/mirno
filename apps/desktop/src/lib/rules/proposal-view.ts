import type {
  Connection,
  ConnectionId,
  Proposal,
  ProposalId,
  ProposalState,
  Receipt,
} from "@mirno/contracts";
import { cardOf } from "./proposal-state";

/**
 * What the proposal tab shows first. Without its connection a change is only something to read, so
 * it has its removed notice and its receipt. Without a project there is nobody to review it for.
 */
export function proposalCard(
  state: ProposalState,
  receipt: Receipt | null,
  has: { connection: boolean; project: boolean },
): "removed" | "review" | "receipt" | "notice" {
  if (!has.connection) return "removed";
  const card = cardOf(state, receipt);
  return card === "review" && !has.project ? (receipt ? "receipt" : "notice") : card;
}

/** Whether the SQL is shown apart from the review card, which carries it itself. */
export const showsProposedSql = (hasConnection: boolean, state: ProposalState): boolean =>
  !hasConnection || cardOf(state, null) !== "review";

/**
 * Where a copy of the change can go: not for a test, a revert, a change that ran or one that was
 * dropped. A dump that can take a test gets one instead of a copy that nothing leads back from.
 */
export function copyTargets(
  proposal: Proposal,
  receipt: Receipt | null,
  others: readonly Connection[],
  dumps: readonly Connection[],
): Connection[] {
  const copyable =
    !proposal.testOf && !proposal.reverts && !receipt && proposal.state.kind !== "discarded";
  return copyable ? others.filter((other) => !dumps.includes(other)) : [];
}

/** Where the change that a test tries out is for, when that change is in the list. */
export function meantFor(
  proposal: Proposal,
  lookup: {
    proposal: (id: ProposalId) => Proposal | null;
    connection: (id: ConnectionId) => Connection | null;
  },
): string | undefined {
  if (!proposal.testOf) return undefined;
  const change = lookup.proposal(proposal.testOf.proposalId);
  return change ? lookup.connection(change.target.connectionId)?.name : undefined;
}
