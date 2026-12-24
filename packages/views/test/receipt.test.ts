import type { Receipt } from "@mirno/contracts";
import { describe, expect, it, vi } from "vitest";
import { receiptCopy } from "../src/format/receipt";
import { reviewTone } from "../src/format/review";

const receipt = (state: string, extra: Record<string, unknown> = {}): Receipt =>
  ({
    state,
    action: "update",
    rows: 2,
    reverts: null,
    committedAt: null,
    ...extra,
  }) as unknown as Receipt;

describe("receipt wording", () => {
  it("says saved only for a committed change", () => {
    expect(receiptCopy(receipt("committed"), "Production")).toMatchObject({
      tone: "success",
      title: "Saved",
      body: "Changed 2 rows in Production.",
    });
    expect(receiptCopy(receipt("committed", { reverts: "rcp_1" }), "Production").title).toBe(
      "Reverted",
    );
  });

  it("never reads a pending or unknown outcome as saved", () => {
    expect(receiptCopy(receipt("pending"), "Production").title).toBe("Waiting for the commit");
    expect(receiptCopy(receipt("unknown"), "Production").tone).toBe("review");
    expect(receiptCopy(receipt("notCommitted"), "Production").title).toBe("Not saved");
  });

  it("counts what a check found without saying what happened", () => {
    const evidence = {
      checkedAt: "2026-12-23T10:00:00Z",
      newValues: 2,
      oldValues: 1,
      other: 0,
    };
    const { title, body } = receiptCopy(receipt("unknown", { evidence }), "Production");
    expect(title).toBe("The outcome is unknown");
    expect(body).toContain("2 rows with the new values, 1 row with the old values.");
    expect(body).not.toMatch(/saved|neither/i);
  });

  it("says whether rows were added or deleted, and where they are now", () => {
    const evidence = { checkedAt: "2026-12-23T10:00:00Z", newValues: 2, oldValues: 1, other: 1 };
    const body = (state: string, action: string) =>
      receiptCopy(receipt(state, { action, evidence }), "Local").body;
    expect(body("committed", "insert")).toBe("Added 2 rows in Local.");
    expect(body("committed", "delete")).toBe("Deleted 2 rows in Local.");
    expect(body("unknown", "insert")).toContain(
      "2 rows there as added, 1 row not there, 1 row there with other values.",
    );
    expect(body("unknown", "delete")).toContain("2 rows gone, 1 row there as before");
  });

  it("treats a state from a newer service as not confirmed", () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => undefined);
    const copy = receiptCopy(receipt("rolledBack"), "Production");
    expect(copy.tone).toBe("review");
    expect(copy.title).not.toBe("Saved");
    expect(warn).toHaveBeenCalled();
    warn.mockRestore();
  });
});

describe("review tone", () => {
  it("looks serious for production and unclassified targets", () => {
    expect(reviewTone("production")).toBe("production");
    expect(reviewTone("unclassified")).toBe("production");
    expect(reviewTone("sandbox")).toBe("accent");
    expect(reviewTone("local")).toBe("accent");
    expect(reviewTone("productionDump")).toBe("accent");
  });
});
