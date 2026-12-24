import type { Connection, ConnectionId, Proposal, ProposalId, Receipt } from "@mirno/contracts";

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
