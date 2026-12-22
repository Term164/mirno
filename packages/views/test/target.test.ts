import { describe, expect, it } from "vitest";
import { presentTarget } from "../src/format/target";
import {
  approveLabel,
  changeVerb,
  daysInWords,
  recoverySentence,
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
});

describe("review copy", () => {
  const plan = {
    table: { schema: "core", name: "accounts" },
    keyColumns: ["id"],
    changedColumns: ["status"],
    rows: [{}, {}, {}],
    sql: "-- deactivate\nUPDATE core.accounts SET status = 'inactive' WHERE id IN (104,118,203)",
    bindings: [],
    warnings: [],
  } as unknown as ChangePlan;

  it("words the heading and the final action from the plan", () => {
    expect(changeVerb(plan.sql)).toBe("Update");
    expect(reviewHeading(plan, "Production")).toBe("Update 3 rows in accounts on Production?");
    expect(approveLabel(plan)).toBe("Approve 3 updates once");
    expect(approveLabel({ ...plan, rows: [{}] } as unknown as ChangePlan)).toBe(
      "Approve 1 update once",
    );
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
