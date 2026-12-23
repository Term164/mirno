import type { Receipt } from "@mirno/contracts";
import { describe, expect, it, vi } from "vitest";
import { receiptCopy } from "../src/format/receipt";
import { reviewTone } from "../src/format/review";

const receipt = (state: string, extra: Record<string, unknown> = {}): Receipt =>
  ({ state, rows: 2, reverts: null, committedAt: null, ...extra }) as unknown as Receipt;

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
