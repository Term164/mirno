import type { ProposalState } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { proposalNotice } from "./proposal-state";

const at = (state: ProposalState | undefined) => proposalNotice(state, "Orders");

describe("proposalNotice", () => {
  it("names the connection in a draft and says nothing was changed", () => {
    expect(at({ kind: "draft" } as ProposalState)).toMatchObject({
      title: "Draft. No changes have been made.",
      body: expect.stringContaining("against Orders"),
    });
  });

  it("counts the rows of a conflict in the singular and the plural", () => {
    const conflict = (n: number) =>
      at({ kind: "conflict", summary: "Edited.", rows: Array(n).fill({}) } as ProposalState);
    expect(conflict(1)?.body).toBe("Edited. Nothing was changed. 1 row differs.");
    expect(conflict(3)?.body).toBe("Edited. Nothing was changed. 3 rows differ.");
  });

  it("announces a failure at once and the rest politely", () => {
    const failed = at({ kind: "failed", error: { message: "No." } } as ProposalState);
    expect(failed).toMatchObject({ tone: "production", live: "alert", body: "No." });
    expect(at({ kind: "expired" })?.live).toBe("status");
  });

  it("has no notice where a card speaks", () => {
    expect(at({ kind: "committed", receiptId: "r" } as ProposalState)).toBeNull();
    expect(at(undefined)).toBeNull();
  });
});
