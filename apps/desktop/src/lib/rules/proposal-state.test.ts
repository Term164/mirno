import type { Connection, ProposalState, Receipt } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import {
  changeStatus,
  changesOff,
  isReviewable,
  proposalNotice,
  receiptActions,
} from "./proposal-state";

const at = (state: ProposalState | undefined) => proposalNotice(state, "Orders");

const receipt = (over: Partial<Receipt>): Receipt =>
  ({
    state: "committed",
    recovery: { kind: "revert", retentionDays: 7 },
    recoveryExpiresAt: "2026-12-30T10:00:00Z",
    revertedBy: null,
    evidence: null,
    ...over,
  }) as Receipt;

describe("proposalNotice", () => {
  it("names the connection in a draft and says nothing was changed", () => {
    expect(at({ kind: "draft" })).toMatchObject({
      title: "Draft. No changes have been made.",
      body: expect.stringContaining("in Orders"),
    });
  });

  it("lets a conflict say itself what changed", () => {
    const summary = "Row 118 of accounts changed since the review. No rows were updated.";
    expect(at({ kind: "conflict", summary, rows: [] })?.title).toBe(summary);
  });

  it("announces a failure at once and the rest politely", () => {
    const failed = at({ kind: "failed", error: { message: "No." } } as ProposalState);
    expect(failed).toMatchObject({ tone: "production", live: "alert", body: "No." });
    expect(at({ kind: "expired" })?.live).toBe("status");
  });

  it("has no notice where a card speaks", () => {
    expect(at({ kind: "committed", receiptId: "r" })).toBeNull();
    expect(at(undefined)).toBeNull();
  });
});

describe("a change in the list", () => {
  it("says where it stands, and that a saved one was reverted since", () => {
    expect(changeStatus({ kind: "draft" }, null)).toBe("Draft");
    const saved = { kind: "committed", receiptId: "r1" } as const;
    expect(changeStatus(saved, null)).toBe("Saved");
    expect(changeStatus(saved, receipt({ revertedBy: "r2" }))).toBe("Saved, then reverted");
    expect(changeStatus({ kind: "outcomeUnknown", receiptId: "r1" }, null)).toBe("Outcome unknown");
  });
});

describe("what can be done next", () => {
  it("offers no review once a change ran, may have run or was dropped", () => {
    expect(isReviewable({ kind: "expired" })).toBe(true);
    for (const state of [
      { kind: "executing" },
      { kind: "discarded" },
      { kind: "committed", receiptId: "r" },
      { kind: "outcomeUnknown", receiptId: "r" },
    ] satisfies ProposalState[]) {
      expect(isReviewable(state), state.kind).toBe(false);
    }
  });

  const now = Date.parse("2026-12-23T10:00:00Z");
  it("offers a revert only while the way back is kept", () => {
    expect(receiptActions(receipt({}), now, true)).toEqual(["revert", "forget"]);
    expect(
      receiptActions(receipt({ recoveryExpiresAt: "2026-12-23T10:00:00Z" }), now, true),
    ).toEqual([]);
    expect(receiptActions(receipt({ revertedBy: "r2" }), now, true)).toEqual([]);
    expect(
      receiptActions(receipt({ recovery: { kind: "none", reason: "Deleted." } }), now, true),
    ).toEqual([]);
  });

  it("never offers a revert or a retry of an unknown outcome, and asks to check first", () => {
    const unknown = receipt({ state: "unknown" });
    expect(receiptActions(unknown, now, true)).toEqual(["check", "forget"]);
    const evidence = { checkedAt: "", newValues: 3, oldValues: 0, other: 0 };
    expect(receiptActions({ ...unknown, evidence }, now, true)).toEqual([
      "check",
      "markSaved",
      "markNotSaved",
      "forget",
    ]);
    const gone = receipt({ state: "unknown", recovery: { kind: "none", reason: "Deleted." } });
    expect(receiptActions(gone, now, true)).toEqual(["markSaved", "markNotSaved"]);
    expect(receiptActions(receipt({ state: "pending" }), now, true)).toEqual([]);
  });

  it("offers nothing that needs the connection once that is removed", () => {
    expect(receiptActions(receipt({}), now, false)).toEqual(["forget"]);
    expect(receiptActions(receipt({ state: "unknown" }), now, false)).toEqual([
      "markSaved",
      "markNotSaved",
      "forget",
    ]);
    expect(receiptActions(receipt({ revertedBy: "r2" }), now, false)).toEqual([]);
  });

  it("gives the reason a connected engine takes no changes", () => {
    const connection = (status: string, kind: string) =>
      ({
        status: { kind: status },
        capabilities: {
          transactionalWrites: { kind, reason: "Not on this engine." },
          recovery: { kind: "available" },
        },
      }) as unknown as Connection;
    expect(changesOff(connection("connected", "disabled"))).toBe("Not on this engine.");
    expect(changesOff(connection("connected", "available"))).toBeNull();
    expect(changesOff(connection("disconnected", "disabled"))).toBeNull();
  });
});
