import {
  unknownKind,
  type ChangeAction,
  type OutcomeEvidence,
  type Receipt,
} from "@mirno/contracts";
import type { NoticeTone } from "../components/notice";
import { pluralRows } from "./cell";
import { actionWords } from "./review";
import { formatUtc } from "./time";

interface FoundWords {
  asChanged: string;
  asBefore: string;
  neither: string;
  /** What somebody else could have done meanwhile. */
  others: string;
}

const UPDATED: FoundWords = {
  asChanged: "with the new values",
  asBefore: "with the old values",
  neither: "with neither",
  others: "written the same values",
};
const FOUND: Record<ChangeAction, FoundWords> = {
  update: UPDATED,
  insert: {
    asChanged: "there as added",
    asBefore: "not there",
    neither: "there with other values",
    others: "added the same rows",
  },
  delete: {
    asChanged: "gone",
    asBefore: "there as before",
    neither: "there with other values",
    others: "deleted the same rows",
  },
};

/** What the last check of an unknown outcome found. It never says what happened. */
export function evidenceSentence(found: OutcomeEvidence, action: ChangeAction): string {
  const words = (FOUND as Partial<typeof FOUND>)[action] ?? UPDATED;
  const parts = [
    `${pluralRows(found.newValues)} ${words.asChanged}`,
    `${pluralRows(found.oldValues)} ${words.asBefore}`,
  ];
  if (found.other > 0) parts.push(`${pluralRows(found.other)} ${words.neither}`);
  return `Checked ${formatUtc(found.checkedAt)}: ${parts.join(", ")}. Someone else could have ${words.others}.`;
}

export interface ReceiptCopy {
  tone: NoticeTone;
  title: string;
  body: string;
}

/** What a receipt says about itself. An unknown state is read as not confirmed, never as saved. */
export function receiptCopy(receipt: Receipt, place: string): ReceiptCopy {
  switch (receipt.state) {
    case "committed":
      return {
        tone: "success",
        title: receipt.reverts ? "Reverted" : "Saved",
        body: `${actionWords(receipt.action).done} ${pluralRows(receipt.rows)} in ${place}.${receipt.committedAt ? ` Committed ${formatUtc(receipt.committedAt)}.` : ""}`,
      };
    case "notCommitted":
      return {
        tone: "neutral",
        title: "Not saved",
        body: "The change was not committed. Nothing was changed.",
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
        body: `The connection closed during commit. The outcome is unknown.${receipt.evidence ? ` ${evidenceSentence(receipt.evidence, receipt.action)}` : ""}`,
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
