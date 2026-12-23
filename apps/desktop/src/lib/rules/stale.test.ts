import { describe, expect, it } from "vitest";
import { staleTitle } from "./stale";

describe("staleTitle", () => {
  it("says reconnecting while the connection is being made", () => {
    expect(staleTitle("Orders", "connecting")).toBe("Stale. Orders is reconnecting.");
  });

  it("says not connected for every other state and for a missing connection", () => {
    for (const status of ["disconnected", "failed", "indexing", null] as const) {
      expect(staleTitle("Orders", status)).toBe("Stale. Orders is not connected.");
    }
  });
});
