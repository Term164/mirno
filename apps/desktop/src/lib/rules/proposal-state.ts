import {
  unknownKind,
  type Connection,
  type DumpTest,
  type Proposal,
  type ProposalState,
  type Receipt,
  type RowsCompared,
} from "@mirno/contracts";
import { shortUtcDate } from "@mirno/views/plain";
import type { NoticeSpec } from "./result-state";
import { NO_APPROVAL, committedTest, type TestCopy, type TestSaid } from "./test-copy";

const notice = (
  tone: NoticeSpec["tone"],
  title: string,
  live: NoticeSpec["live"],
  body?: string,
): NoticeSpec => ({ tone, title, live, compact: false, buttons: [], ...(body ? { body } : {}) });

const rowsText = (count: number): string => (count === 1 ? "1 row" : `${count} rows`);

type Kind = ProposalState["kind"];
type Of<K extends Kind> = Extract<ProposalState, { kind: K }>;

/** What a state means for the windows. A new state does not compile until each question is answered. */
interface StateRule<S extends ProposalState> {
  /** Whether the review window has something to do. */
  reviewable: boolean;
  /** Whether nothing is wrong and only a person's review is missing. */
  waits: boolean;
  /** Whether a person may throw the change away. */
  discardable: boolean;
  /** Whether the card with the preview and the approval is shown. Otherwise a receipt or a notice. */
  reviewCard: boolean;
  /** The button that asks for fresh values, if one makes sense. */
  refreshLabel: string | null;
  /** Where the change stands, in a few words for a list. */
  status(state: S, receipt: Receipt | null): string;
  /** What the state says about itself when no card shows. Not known is shown when no receipt is there. */
  notice(state: S, connectionName: string, isRevert: boolean): NoticeSpec | null;
  /** What a test of the change on a dump says. */
  test(state: S, ran: { receipt: Receipt | null; compared: RowsCompared | null }): TestSaid;
}

const NOT_CHANGED: TestSaid = {
  tone: "neutral",
  done: false,
  sentences: ["The dump has not been changed yet."],
};
const untested = (...sentences: string[]): TestSaid => ({ tone: "review", done: false, sentences });

const STATE_RULES: { [K in Kind]: StateRule<Of<K>> } = {
  draft: {
    reviewable: true,
    waits: true,
    discardable: true,
    reviewCard: false,
    refreshLabel: "Show the rows",
    status: () => "Draft",
    notice: (_, connectionName) =>
      notice(
        "info",
        "Draft. No changes have been made.",
        "status",
        `The review looks up which rows would change in ${connectionName} and shows their old and new values.`,
      ),
    test: () => NOT_CHANGED,
  },
  previewed: {
    reviewable: true,
    waits: true,
    discardable: true,
    reviewCard: true,
    refreshLabel: null,
    status: () => "Waiting for review",
    notice: ({ plan }, connectionName) =>
      notice(
        "review",
        "Waiting for your review. No changes have been made.",
        "status",
        `The review window shows the old and new values of ${rowsText(plan.rows.length)} in ${connectionName}.`,
      ),
    test: () => NOT_CHANGED,
  },
  expired: {
    reviewable: true,
    waits: false,
    discardable: true,
    reviewCard: false,
    refreshLabel: "Refresh preview",
    status: () => "Preview expired",
    notice: () =>
      notice(
        "review",
        "This preview expired",
        "status",
        "Fetch current values before approving. No changes have been made.",
      ),
    test: () => NOT_CHANGED,
  },
  ineligible: {
    reviewable: true,
    waits: false,
    discardable: true,
    reviewCard: false,
    refreshLabel: "Try again",
    status: () => "Cannot be applied",
    notice: (state) => notice("review", "Mirno cannot apply this change", "status", state.reason),
    test: (state) => untested("Mirno cannot apply the change to the dump.", state.reason),
  },
  discarded: {
    reviewable: false,
    waits: false,
    discardable: false,
    reviewCard: false,
    refreshLabel: null,
    status: () => "Discarded",
    notice: () => notice("neutral", "Discarded. No changes were made.", "status"),
    test: () => NOT_CHANGED,
  },
  executing: {
    reviewable: false,
    waits: false,
    discardable: false,
    reviewCard: false,
    refreshLabel: null,
    status: () => "Being applied",
    notice: () =>
      notice(
        "info",
        "Applying the change",
        "status",
        "This window cannot cancel it. The result appears here when the database answers.",
      ),
    test: () => ({
      tone: "neutral",
      done: false,
      sentences: ["The test is being applied to the dump."],
    }),
  },
  committed: {
    reviewable: false,
    waits: false,
    discardable: false,
    reviewCard: false,
    refreshLabel: null,
    status: (_, receipt) => (receipt?.revertedBy ? "Saved, then reverted" : "Saved"),
    notice: () => null,
    test: (_, { receipt, compared }) => committedTest(receipt, compared),
  },
  conflict: {
    reviewable: true,
    waits: false,
    discardable: false,
    reviewCard: false,
    refreshLabel: "Refresh preview",
    status: () => "Conflict, not saved",
    notice: (state, _, isRevert) =>
      notice(
        "review",
        state.summary,
        "status",
        isRevert
          ? "A revert needs the rows as the change left them. To change them anyway, write a new change."
          : "Refresh the preview to review the rows as they are now.",
      ),
    test: (state) => untested(state.summary),
  },
  failed: {
    reviewable: true,
    waits: false,
    discardable: false,
    reviewCard: false,
    refreshLabel: "Try again",
    status: () => "Not saved",
    notice: (state) =>
      notice("production", "The change was not made", "alert", state.error.message),
    test: (state) => untested("The dump was not changed.", state.error.message),
  },
  outcomeUnknown: {
    reviewable: false,
    waits: false,
    discardable: false,
    reviewCard: false,
    refreshLabel: null,
    status: () => "Outcome unknown",
    notice: () =>
      notice(
        "review",
        "The outcome is unknown",
        "status",
        "The connection closed during commit. Do not run the change again before you have checked the rows.",
      ),
    test: () => untested("The outcome of the test is unknown."),
  },
};

/** A state from a newer service: nothing is offered for it and nothing is said. */
const UNKNOWN: StateRule<ProposalState> = {
  reviewable: false,
  waits: false,
  discardable: false,
  reviewCard: false,
  refreshLabel: null,
  status: () => "Unknown",
  notice: () => null,
  test: () => NOT_CHANGED,
};

/** The rule of one state. The methods take the union, which the table above has checked per kind. */
function ruleOf(state: ProposalState): StateRule<ProposalState> {
  const rule: StateRule<ProposalState> | undefined = STATE_RULES[state.kind];
  return rule ?? unknownKind(state as never, UNKNOWN, "proposal state");
}

/** What a proposal says about itself when its card is not showing. */
export function proposalNotice(
  state: ProposalState | undefined,
  connectionName: string,
  isRevert = false,
): NoticeSpec | null {
  return state ? ruleOf(state).notice(state, connectionName, isRevert) : null;
}

/** Which card a window shows for a change: the preview, the receipt it has, or a notice. */
export function cardOf(
  state: ProposalState,
  receipt: Receipt | null,
): "review" | "receipt" | "notice" {
  if (ruleOf(state).reviewCard) return "review";
  return receipt ? "receipt" : "notice";
}

/** Whether nothing is wrong and only a person's review is missing. Said quietly, not as a warning. */
export const waitsForReview = (state: ProposalState): boolean => ruleOf(state).waits;

/** Whether the review window has something to do for this proposal. */
export const isReviewable = (state: ProposalState): boolean => ruleOf(state).reviewable;

export const canDiscard = (state: ProposalState): boolean => ruleOf(state).discardable;

export const refreshLabel = (state: ProposalState): string | null => ruleOf(state).refreshLabel;

/** Where a change stands, in a few words for a list. */
export const changeStatus = (state: ProposalState, receipt: Receipt | null): string =>
  ruleOf(state).status(state, receipt);

/** What a test says about the change it tries out. It is evidence, so it never looks like a success. */
export function testCopy({ proposal, receipt, connectionName, compared }: DumpTest): TestCopy {
  const { state } = proposal;
  const said = ruleOf(state).test(state, { receipt, compared });
  const day = proposal.testOf?.snapshotAt ? shortUtcDate(proposal.testOf.snapshotAt) : null;
  const place = day ? `${connectionName} · ${day} snapshot` : connectionName;
  return {
    tone: said.tone,
    title: `${said.done ? "Tested" : "Test"} on ${place}`,
    body: [...said.sentences, NO_APPROVAL].join(" "),
  };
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

/** The receipt a change has once it ran. */
export function receiptOf(proposal: Proposal, receipts: readonly Receipt[]): Receipt | null {
  const { state } = proposal;
  if (!("receiptId" in state)) return null;
  return receipts.find((r) => r.id === state.receiptId) ?? null;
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

/** Rarely wanted and not undoable, so they are offered apart from the others and more quietly. */
export const QUIET_RECEIPT_ACTIONS: ReadonlySet<ReceiptAction> = new Set(["forget"]);

/** What an action does, where its name alone does not say what it costs. */
export const RECEIPT_ACTION_NOTES: Partial<Record<ReceiptAction, string>> = {
  forget: "Deletes the values kept for a revert. After that this change cannot be reverted here.",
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
