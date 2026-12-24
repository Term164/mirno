import type { DumpTest, ProposalState } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { sampleTest } from "../testing/review-memory";
import { testCopy } from "./proposal-state";

const inState = (state: ProposalState): DumpTest => {
  const test = sampleTest({ receipt: null, compared: null });
  return { ...test, proposal: { ...test.proposal, state } };
};

describe("testCopy", () => {
  it("never looks like a success and always says that it approves nothing", () => {
    const states: ProposalState[] = [
      { kind: "draft" },
      { kind: "expired" },
      { kind: "executing" },
      { kind: "ineligible", reason: "No primary key." },
      { kind: "conflict", summary: "1 row changed.", rows: [] },
      { kind: "failed", error: { code: "TIMED_OUT", message: "Too slow." } },
      { kind: "outcomeUnknown", receiptId: "rcp" },
    ];
    for (const copy of [sampleTest(), ...states.map(inState)].map(testCopy)) {
      expect(copy.tone).not.toBe("success");
      expect(copy.body).toMatch(/A test does not approve this change\.$/);
    }
    expect(testCopy(inState(states[3]!)).body).toContain("No primary key.");
    expect(testCopy(inState({ kind: "executing" })).body).toContain("is being applied");
  });

  it("counts the rows that differ and stands out then", () => {
    const compared = { same: 1, otherValues: 2, onlyHere: 0, onlyInTest: 1 };
    const copy = testCopy(sampleTest({ compared }));
    expect(copy.tone).toBe("review");
    expect(copy.body).toContain(
      "Compared with this preview: 1 row with the same old values, 2 rows with other old values, 1 row only in the test.",
    );
  });

  it("says nothing about rows it could not compare", () => {
    const copy = testCopy(sampleTest({ compared: null }));
    expect(copy.body).toMatch(/^Changed 3 rows on the dump\./);
    expect(copy.body).not.toContain("same");
  });
});
