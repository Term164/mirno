import type { ProposalState } from "@mirno/contracts";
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
        `This change has not been previewed yet. Review is not available until Mirno has checked it against ${connectionName} and shown exactly which rows would change.`,
      );
    case "expired":
      return notice(
        "review",
        "The preview expired",
        "status",
        "Nothing was changed. A new preview is needed before anyone can review this.",
      );
    case "ineligible":
      return notice("review", "This cannot be reviewed", "status", state.reason);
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
      return notice(
        "review",
        "The data changed since the preview",
        "status",
        `${state.summary} Nothing was changed. ${state.rows.length} ${state.rows.length === 1 ? "row differs" : "rows differ"}.`,
      );
    case "failed":
      return notice("production", "The change failed", "alert", state.error.message);
    case "outcomeUnknown":
      return notice(
        "review",
        "The outcome is not known",
        "status",
        "The database connection was lost while applying this change. Check the database before trying again.",
      );
    default:
      return null;
  }
}
