import { unknownKind, type Receipt } from "@mirno/contracts";
import type { NoticeTone } from "../components/notice";
import { pluralRows } from "./review";
import { formatUtc } from "./time";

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
        body: "The connection closed during commit. Check the target before trying again.",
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
