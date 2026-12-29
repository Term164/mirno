import { describe, expect, it } from "vitest";
import type { ConnectionId, Receipt } from "@mirno/contracts";
import { changeSince, replacedSince, staleTitle } from "./stale";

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

describe("replacedSince", () => {
  it("counts only a copy that came after the rows were read", () => {
    const at = "2026-01-02T10:00:00Z";
    expect(replacedSince(at, "2026-01-02T09:00:00Z")).toBe(at);
    expect(replacedSince(at, "2026-01-02T11:00:00Z")).toBeNull();
    expect(replacedSince(undefined, at)).toBeNull();
    expect(replacedSince(at, null)).toBeNull();
  });
});

describe("changeSince", () => {
  const orders = "c-orders" as ConnectionId;
  const receipt = (extra: Partial<Receipt>): Receipt =>
    ({
      id: "r1",
      title: "Fix a name",
      rows: 1,
      state: "committed",
      committedAt: "2026-01-02T10:05:00Z",
      target: { connectionId: orders },
      ...extra,
    }) as Receipt;
  const readAt = "2026-01-02T10:00:00Z";

  it("finds a change committed on the same connection after the rows were read", () => {
    expect(changeSince([receipt({})], orders, readAt)).toEqual({
      title: "Fix a name",
      rows: 1,
      at: "2026-01-02T10:05:00Z",
    });
  });

  it("names the newest of several", () => {
    const later = receipt({ title: "Later", committedAt: "2026-01-02T11:00:00Z" });
    expect(changeSince([receipt({}), later], orders, readAt)?.title).toBe("Later");
  });

  it("ignores a change before the read, on another connection, or one that did not commit", () => {
    const other = { connectionId: "c-other" } as Receipt["target"];
    expect(
      changeSince([receipt({ committedAt: "2026-01-02T09:00:00Z" })], orders, readAt),
    ).toBeNull();
    expect(changeSince([receipt({ target: other })], orders, readAt)).toBeNull();
    expect(changeSince([receipt({ state: "unknown" })], orders, readAt)).toBeNull();
    expect(
      changeSince([receipt({ state: "notCommitted", committedAt: null })], orders, readAt),
    ).toBeNull();
    expect(changeSince([receipt({})], orders, null)).toBeNull();
  });
});
