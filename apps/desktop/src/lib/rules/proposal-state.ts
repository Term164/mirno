import type { Connection, Proposal, ProposalState, Receipt } from "@mirno/contracts";
import type { NoticeSpec } from "./result-state";

const notice = (
  tone: NoticeSpec["tone"],
  title: string,
  live: NoticeSpec["live"],
  body?: string,
): NoticeSpec => ({ tone, title, live, compact: false, buttons: [], ...(body ? { body } : {}) });

/**
 * What a proposal says about itself when its card is not showing. A previewed or committed
 * proposal has a card of its own, so it has no notice here. Not known is shown only when no
 * receipt is there to say it.
 */
export function proposalNotice(
  state: ProposalState | undefined,
  connectionName: string,
): NoticeSpec | null {
  switch (state?.kind) {
    case "draft":
      return notice(
        "info",
        "Draft. No changes have been made.",
        "status",
        `The review looks up which rows would change in ${connectionName} and shows their old and new values.`,
      );
    case "expired":
      return notice(
        "review",
        "This preview expired",
        "status",
        "Fetch current values before approving. No changes have been made.",
      );
    case "ineligible":
      return notice("review", "Mirno cannot apply this change", "status", state.reason);
    case "discarded":
      return notice("neutral", "Discarded. No changes were made.", "status");
    case "executing":
      return notice(
        "info",
        "Applying the change",
        "status",
        "This window cannot cancel it. The result appears here when the database answers.",
      );
    case "conflict":
      return notice("review", state.summary, "status");
    case "failed":
      return notice("production", "The change was not made", "alert", state.error.message);
    case "outcomeUnknown":
      return notice(
        "review",
        "The outcome is unknown",
        "status",
        "The connection closed during commit. Do not run the change again before you have checked the rows.",
      );
    default:
      return null;
  }
}

/** What still holds for a change whose connection was removed. Its receipt stays. */
export function removedNotice(ran: boolean): NoticeSpec {
  return notice(
    "neutral",
    "The connection was removed",
    "status",
    ran
      ? "Nothing can run on it any more, so Mirno cannot check or revert this change."
      : "Nothing can run on it any more, so Mirno cannot apply this change.",
  );
}

/** Where a change stands, in a few words for a list. */
export function changeStatus(state: ProposalState, receipt: Receipt | null): string {
  switch (state.kind) {
    case "draft":
      return "Draft";
    case "previewed":
      return "Waiting for review";
    case "expired":
      return "Preview expired";
    case "ineligible":
      return "Cannot be applied";
    case "discarded":
      return "Discarded";
    case "executing":
      return "Being applied";
    case "conflict":
      return "Conflict, not saved";
    case "failed":
      return "Not saved";
    case "committed":
      return receipt?.revertedBy ? "Saved, then reverted" : "Saved";
    case "outcomeUnknown":
      return "Outcome unknown";
  }
}

/** The receipt a change has once it ran. */
export function receiptOf(proposal: Proposal, receipts: readonly Receipt[]): Receipt | null {
  const { state } = proposal;
  if (!("receiptId" in state)) return null;
  return receipts.find((r) => r.id === state.receiptId) ?? null;
}

/** Whether the review window has something to do for this proposal. */
export function isReviewable(state: ProposalState): boolean {
  switch (state.kind) {
    case "draft":
    case "previewed":
    case "expired":
    case "ineligible":
    case "conflict":
    case "failed":
      return true;
    default:
      return false;
  }
}

/** What the two values of a conflicting row are called. */
export const conflictWords = (proposal: Proposal) => ({
  before: proposal.reverts ? "Saved" : "Reviewed",
  after: "Current",
  same: "Another column changed",
});

/** Why this connection takes no changes, or null when it does or has not been asked yet. */
export function changesOff(connection: Connection): string | null {
  if (connection.status.kind !== "connected") return null;
  const { transactionalWrites, recovery } = connection.capabilities;
  if (transactionalWrites.kind === "disabled") return transactionalWrites.reason;
  return recovery.kind === "disabled" ? recovery.reason : null;
}

export type ReceiptAction = "revert" | "check" | "markSaved" | "markNotSaved" | "forget";

export const RECEIPT_ACTION_LABELS: Record<ReceiptAction, string> = {
  revert: "Revert",
  check: "Check outcome",
  markSaved: "Mark as saved",
  markNotSaved: "Mark as not saved",
  forget: "Delete old values",
};

/** What a person can do with a receipt now. Without its connection nothing can be run or read. */
export function receiptActions(
  receipt: Receipt,
  now: number,
  hasConnection: boolean,
): ReceiptAction[] {
  const kept =
    receipt.recovery.kind === "revert" &&
    receipt.revertedBy === null &&
    (receipt.recoveryExpiresAt === null || Date.parse(receipt.recoveryExpiresAt) > now);
  switch (receipt.state) {
    case "committed":
      if (!kept) return [];
      return hasConnection ? ["revert", "forget"] : ["forget"];
    case "unknown": {
      const canCheck = kept && hasConnection;
      // When nothing can be checked, only the person can say what happened.
      const decide: ReceiptAction[] =
        receipt.evidence || !canCheck ? ["markSaved", "markNotSaved"] : [];
      return [
        ...(canCheck ? ["check" as const] : []),
        ...decide,
        ...(kept ? ["forget" as const] : []),
      ];
    }
    default:
      return [];
  }
}
