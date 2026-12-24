import type { Receipt, RowsCompared } from "@mirno/contracts";
import { formatUtc, pluralRows, type NoticeTone } from "@mirno/views/plain";

/** What a test says before its title and the line that it approves nothing are put around it. */
export interface TestSaid {
  tone: NoticeTone;
  /** Whether the test has run, which is the difference between "Tested on" and "Test on". */
  done: boolean;
  sentences: string[];
}

export interface TestCopy {
  tone: NoticeTone;
  title: string;
  body: string;
}

export const NO_APPROVAL = "A test does not approve this change.";

function comparedSentence(found: RowsCompared): string {
  const { same, otherValues, onlyHere, onlyInTest } = found;
  if (otherValues + onlyHere + onlyInTest === 0) {
    return same === 1
      ? "It was the same row with the same old values."
      : `They were the same ${same} rows with the same old values.`;
  }
  const parts = [
    [same, "with the same old values"],
    [otherValues, "with other old values"],
    [onlyHere, "only in this preview"],
    [onlyInTest, "only in the test"],
  ] as const;
  const shown = parts.filter(([count]) => count > 0);
  return `Compared with this preview: ${shown.map(([count, what]) => `${pluralRows(count)} ${what}`).join(", ")}.`;
}

/** A test that ran. It stands out when the dump held other rows than the preview showed. */
export function committedTest(receipt: Receipt | null, compared: RowsCompared | null): TestSaid {
  const sentences = [`Changed ${pluralRows(receipt?.rows ?? 0)} on the dump.`];
  if (receipt?.committedAt) sentences.push(`Committed ${formatUtc(receipt.committedAt)}.`);
  if (compared) sentences.push(comparedSentence(compared));
  if (receipt?.revertedBy) sentences.push("The test was reverted on the dump afterwards.");
  const differs = compared && compared.otherValues + compared.onlyHere + compared.onlyInTest > 0;
  return { tone: differs ? "review" : "neutral", done: true, sentences };
}
