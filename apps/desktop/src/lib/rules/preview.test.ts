import type { ProposalState } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { stateAt } from "./preview";

describe("a preview whose time runs out", () => {
  const previewed = {
    kind: "previewed",
    expiresAt: "2026-12-24T10:00:00Z",
  } as unknown as ProposalState;
  const end = Date.parse("2026-12-24T10:00:00Z");

  it("is shown as expired at once, without word from the service", () => {
    expect(stateAt(previewed, end - 1000)).toBe(previewed);
    expect(stateAt(previewed, end)).toEqual({ kind: "expired" });
    expect(stateAt(previewed, end + 60_000)).toEqual({ kind: "expired" });
  });

  it("leaves every other state as it is", () => {
    const draft: ProposalState = { kind: "draft" };
    expect(stateAt(draft, end)).toBe(draft);
  });
});
