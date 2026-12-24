import { describe, expect, it } from "vitest";
import { placeLabel, presentTarget } from "../src/format/target";
import {
  approveLabel,
  changeVerb,
  daysInWords,
  recoverySentence,
  reviewColumns,
  reviewHeading,
} from "../src/format/review";
import type { ChangePlan } from "@mirno/contracts";

describe("target grammar", () => {
  it("matches the grammar table exactly", () => {
    expect(presentTarget({ environment: "local", permission: "reviewChanges" }).text).toBe(
      "Local · Review changes",
    );
    expect(presentTarget({ environment: "sandbox", permission: "reviewChanges" }).text).toBe(
      "Sandbox · Review changes",
    );
    expect(
      presentTarget({
        environment: "productionDump",
        permission: "readOnly",
        snapshotAt: "2026-12-18T02:00:00Z",
      }).text,
    ).toBe("Production dump · 18 Dec snapshot");
    expect(presentTarget({ environment: "production", permission: "readOnly" }).text).toBe(
      "Production · Read only",
    );
    expect(presentTarget({ environment: "unclassified", permission: "restricted" }).text).toBe(
      "Unknown · Restricted",
    );
  });

  it("says when the detail is the day of a dump and not what is allowed", () => {
    const dump = { environment: "productionDump", permission: "readOnly" } as const;
    expect(presentTarget({ ...dump, snapshotAt: "2026-12-18T02:00:00Z" }).snapshot).toBe(true);
    expect(presentTarget(dump).snapshot).toBe(false);
    expect(presentTarget({ environment: "production", permission: "readOnly" }).snapshot).toBe(
      false,
    );
  });

  it("keeps environment and permission as separate fields", () => {
    const p = presentTarget({ environment: "production", permission: "reviewChanges" });
    expect(p.environment).toBe("Production");
    expect(p.detail).toBe("Review changes");
    expect(p.tone).toBe("production");
  });

  it("falls back to the permission for a dump with no snapshot time", () => {
    expect(presentTarget({ environment: "productionDump", permission: "readOnly" }).detail).toBe(
      "Read only",
    );
  });

  it("names the connection in a sentence when its environment is not known", () => {
    expect(placeLabel("production", "Main")).toBe("Production");
    expect(placeLabel("unclassified", "Main")).toBe("Main");
  });
});

describe("review copy", () => {
  const plan = {
    table: { schema: "core", name: "accounts" },
    keyColumns: ["id"],
    changedColumns: ["status"],
    rows: [{}, {}, {}],
    sql: "-- deactivate\nUPDATE core.accounts SET status = 'inactive' WHERE id IN (104,118,203)",
    warnings: [],
  } as unknown as ChangePlan;

  it("words the heading and the final action from the plan", () => {
    expect(changeVerb(plan.sql)).toBe("Update");
    expect(approveLabel(3)).toBe("Approve 3 updates once");
    expect(approveLabel(1)).toBe("Approve 1 update once");
    expect(reviewHeading(plan, "Production")).toBe("Update 3 rows in accounts on Production?");
  });

  it("names both values of each changed column after the key", () => {
    const cell = (column: string) => ({ column, value: { t: "null" as const } });
    const rows = [{ key: [cell("id")], before: [cell("status")], after: [] }];
    const words = { before: "Expected", after: "Now" };
    expect(reviewColumns(rows, words).map((c) => c.header)).toEqual([
      "id",
      "Expected status",
      "Now status",
    ]);
    expect(reviewColumns([], words)).toEqual([]);
  });

  it("states recovery truthfully", () => {
    expect(recoverySentence({ kind: "revert", retentionDays: 7 })).toBe(
      "Revert is available for seven days if these rows remain unchanged.",
    );
    expect(recoverySentence({ kind: "none", reason: "The table has no key." })).toBe(
      "No revert is available. The table has no key.",
    );
    expect(daysInWords(1)).toBe("one day");
    expect(daysInWords(14)).toBe("14 days");
  });
});
