import { unknownKind, type OutcomeEvidence, type Receipt } from "@mirno/contracts";
import type { NoticeTone } from "../components/notice";
import { pluralRows } from "./review";
import { formatUtc } from "./time";

/** What the last check of an unknown outcome found. It never says what happened. */
export function evidenceSentence(found: OutcomeEvidence): string {
  const parts = [
    `${pluralRows(found.newValues)} with the new values`,
    `${pluralRows(found.oldValues)} with the old values`,
  ];
  if (found.other > 0) parts.push(`${pluralRows(found.other)} with neither`);
  return `Checked ${formatUtc(found.checkedAt)}: ${parts.join(", ")}. Someone else could have written the same values.`;
}

export interface ReceiptCopy {
  tone: NoticeTone;
  title: string;
  body: string;
}

/** What a receipt says about itself. An unknown state is read as not confirmed, never as saved. */
export function receiptCopy(receipt: Receipt, environmentLabel: string): ReceiptCopy {
  switch (receipt.state) {
    case "committed":
      return {
        tone: "success",
        title: receipt.reverts ? "Reverted" : "Saved",
        body: `Changed ${pluralRows(receipt.rows)} in ${environmentLabel}.${receipt.committedAt ? ` Committed ${formatUtc(receipt.committedAt)}.` : ""}`,
      };
    case "notCommitted":
      return {
        tone: "neutral",
        title: "Not saved",
        body: "The change was not committed. No rows were updated.",
      };
    case "pending":
      return {
        tone: "info",
        title: "Waiting for the commit",
        body: "The change has not been confirmed yet. Do not assume it has run.",
      };
    case "unknown":
      return {
        tone: "review",
        title: "The outcome is unknown",
        body: `The connection closed during commit. The outcome is unknown.${receipt.evidence ? ` ${evidenceSentence(receipt.evidence)}` : ""}`,
      };
    default:
      return unknownKind(
        receipt.state,
        {
          tone: "review",
          title: "The outcome is unknown",
          body: "This window does not know this state. Check the target before trying again.",
        },
        "receipt state",
      );
  }
}
