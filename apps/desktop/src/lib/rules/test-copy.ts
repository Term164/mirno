import type { DumpTest, RowsCompared } from "@mirno/contracts";
import { formatUtc, pluralRows, shortUtcDate, type NoticeTone } from "@mirno/views";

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

export interface TestCopy {
  tone: NoticeTone;
  title: string;
  body: string;
}

const NO_APPROVAL = "A test does not approve this change.";

/** What a test says about the change it tries out. It is evidence, so it never looks like a success. */
export function testCopy({ proposal, receipt, connectionName, compared }: DumpTest): TestCopy {
  const day = proposal.testOf?.snapshotAt ? shortUtcDate(proposal.testOf.snapshotAt) : null;
  const place = day ? `${connectionName} · ${day} snapshot` : connectionName;
  const copy = (tone: NoticeTone, done: boolean, ...sentences: string[]): TestCopy => ({
    tone,
    title: `${done ? "Tested" : "Test"} on ${place}`,
    body: [...sentences, NO_APPROVAL].join(" "),
  });
  const { state } = proposal;
  switch (state.kind) {
    case "committed": {
      const sentences = [`Changed ${pluralRows(receipt?.rows ?? 0)} on the dump.`];
      if (receipt?.committedAt) sentences.push(`Committed ${formatUtc(receipt.committedAt)}.`);
      if (compared) sentences.push(comparedSentence(compared));
      if (receipt?.revertedBy) sentences.push("The test was reverted on the dump afterwards.");
      const differs =
        compared && compared.otherValues + compared.onlyHere + compared.onlyInTest > 0;
      return copy(differs ? "review" : "neutral", true, ...sentences);
    }
    case "ineligible":
      return copy("review", false, "Mirno cannot apply the change to the dump.", state.reason);
    case "conflict":
      return copy("review", false, state.summary);
    case "failed":
      return copy("review", false, "The dump was not changed.", state.error.message);
    case "outcomeUnknown":
      return copy("review", false, "The outcome of the test is unknown.");
    case "executing":
      return copy("neutral", false, "The test is being applied to the dump.");
    default:
      return copy("neutral", false, "The dump has not been changed yet.");
  }
}
