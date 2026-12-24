import type { Cell, ResultEditing } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import {
  CellEdits,
  fieldText,
  whyNot,
  whyNotDeleted,
  withLineBreaksOf,
} from "../src/grid/edits.svelte";
import { GeneratedRows } from "../src/grid/rows.svelte";

const text = (v: string, truncated = false): Cell => ({ t: "text", v, truncated, bytes: v.length });
const NULL: Cell = { t: "null" };

describe("edited cells", () => {
  it("counts cells and rows, and lists them in the order of the result", () => {
    const edits = new CellEdits();
    edits.set(4, 1, "b", text("a"));
    edits.set(0, 2, null, text("a"));
    edits.set(4, 0, "5", { t: "int", v: "4" });
    expect([edits.count, edits.rowCount]).toEqual([3, 2]);
    expect(edits.list().map(({ row, col }) => [row, col])).toEqual([
      [0, 2],
      [4, 0],
      [4, 1],
    ]);
  });

  it("is no edit when the database has the value already", () => {
    const edits = new CellEdits();
    expect(edits.set(0, 0, "b", text("a"))).toBe(true);
    expect(edits.set(0, 0, "a", text("a"))).toBe(false);
    expect(edits.set(0, 1, null, NULL)).toBe(false);
    expect(edits.count).toBe(0);
  });

  it("keeps NULL and an empty text apart", () => {
    const edits = new CellEdits();
    expect(edits.set(0, 0, "", NULL)).toBe(true);
    expect(edits.set(0, 1, null, text(""))).toBe(true);
    expect(edits.shown(0, 0, NULL)).toMatchObject({ t: "text", v: "" });
    expect(edits.shown(0, 1, text(""))).toEqual(NULL);
  });

  it("lets go of what was sent, but not of a cell that was edited again since", () => {
    const edits = new CellEdits();
    edits.set(0, 0, "b", text("a"));
    edits.set(1, 0, "b", text("a"));
    const sent = edits.list();
    edits.set(1, 0, "c", text("a"));
    edits.drop(sent);
    expect(edits.list()).toEqual([{ row: 1, col: 0, value: "c" }]);
  });

  it("puts the edits into the rows that are copied", () => {
    const edits = new CellEdits();
    edits.set(1, 0, "new", text("old"));
    const rows = edits.over(new GeneratedRows(2, () => [text("old"), NULL]));
    expect(rows.rowAt(0)).toEqual([text("old"), NULL]);
    expect(rows.rowAt(1)?.[0]).toMatchObject({ v: "new" });
    expect(rows.rowAt(2)).toBeUndefined();
  });
});

describe("line breaks", () => {
  it("keeps the kind that the text had", () => {
    expect(fieldText(text("a\r\nb\rc\nd"))).toBe("a\nb\nc\nd");
    expect(withLineBreaksOf("a\nb\nc", "a\r\nb")).toBe("a\r\nb\r\nc");
    expect(withLineBreaksOf("a\nb", "a\rb\rc")).toBe("a\rb");
    expect(withLineBreaksOf("a\nb", "a")).toBe("a\nb");
  });
});

describe("why rows cannot be deleted", () => {
  const rules = (rows: Extract<ResultEditing, { kind: "editable" }>["rows"]): ResultEditing => ({
    kind: "editable",
    table: { schema: "main", name: "people" },
    columns: [],
    rows,
  });

  it("says what the service says, and waits for edited cells", () => {
    const edits = new CellEdits();
    const allowed = rules({ kind: "allowed", columns: [] });
    expect(whyNotDeleted({ rules: allowed, edits })).toBeNull();
    expect(whyNotDeleted({ rules: null, edits })).toMatch(/still checking/);
    expect(whyNotDeleted({ rules: { kind: "readOnly", reason: "No key." }, edits })).toBe(
      "No key.",
    );
    const refused = rules({ kind: "refused", reason: "Only on Local." });
    expect(whyNotDeleted({ rules: refused, edits })).toBe("Only on Local.");
    edits.set(0, 0, "b", text("a"));
    expect(whyNotDeleted({ rules: allowed, edits })).toMatch(/Review or discard/);
  });
});

describe("why a cell cannot be edited", () => {
  const rules: ResultEditing = {
    kind: "editable",
    rows: { kind: "allowed", columns: [] },
    table: { schema: "main", name: "t" },
    columns: [
      { columnId: "a", nullable: true, readOnly: null, choices: [] },
      { columnId: "b", nullable: false, readOnly: "This is the key.", choices: [] },
    ],
  };

  it("says what the service says, and what the cell itself rules out", () => {
    expect(whyNot(rules, 0, text("a"))).toBeNull();
    expect(whyNot(rules, 0, NULL)).toBeNull();
    expect(whyNot(rules, 1, text("a"))).toBe("This is the key.");
    expect(whyNot({ kind: "readOnly", reason: "No key." }, 0, text("a"))).toBe("No key.");
    expect(whyNot(null, 0, text("a"))).toMatch(/still checking/);
    expect(whyNot(rules, 0, undefined)).toMatch(/not been loaded/);
    expect(whyNot(rules, 0, text("a", true))).toMatch(/not shown in full/);
    expect(whyNot(rules, 0, text("a\nb\r\nc"))).toMatch(/line breaks/);
    expect(whyNot(rules, 0, text("a\r\nb\r\nc"))).toBeNull();
    expect(whyNot(rules, 0, { t: "bytes", size: 3 })).toMatch(/Binary/);
    expect(whyNot(rules, 0, { t: "unsupported", type: "x" })).toMatch(/cannot show/);
  });
});
