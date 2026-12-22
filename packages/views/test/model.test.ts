import type { Cell, ResultColumn } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import {
  alignmentFor,
  copyText,
  displayCell,
  formatBytes,
  signedNumber,
  tsvField,
} from "../src/format/cell";
import {
  boundsOf,
  buildView,
  compareDecimalStrings,
  moveFocus,
  nextSort,
  prettyJson,
  selectionToTsv,
} from "../src/grid/model";
import { GeneratedRows } from "../src/grid/rows.svelte";

const col = (id: string, type: ResultColumn["type"], name = id): ResultColumn => ({
  id,
  name,
  type,
  databaseType: type,
});
const text = (v: string, truncated = false): Cell => ({ t: "text", v, truncated, bytes: v.length });
const int = (v: string): Cell => ({ t: "int", v });

describe("cell display", () => {
  it("tells NULL from an empty string", () => {
    expect(displayCell({ t: "null" })).toMatchObject({ kind: "null", text: "NULL" });
    expect(displayCell(text(""))).toMatchObject({ kind: "empty", text: '""' });
    expect(displayCell(text(""))).not.toEqual(displayCell({ t: "null" }));
  });

  it("keeps every digit of a 64-bit integer and an extreme decimal", () => {
    expect(displayCell(int("9223372036854775807")).text).toBe("9223372036854775807");
    expect(displayCell({ t: "decimal", v: "12345678901234567890.123456789012345678" }).text).toBe(
      "12345678901234567890.123456789012345678",
    );
  });

  it("shows binary as a size and marks truncated text", () => {
    expect(displayCell({ t: "bytes", size: 2048 }).text).toBe("binary · 2.00 KiB");
    expect(displayCell(text("abc", true))).toMatchObject({ truncated: true });
    expect(formatBytes(12)).toBe("12 B");
  });

  it("never turns text into markup", () => {
    expect(displayCell(text("<img src=x onerror=alert(1)>")).text).toBe(
      "<img src=x onerror=alert(1)>",
    );
  });

  it("left-aligns identifiers and right-aligns quantities", () => {
    expect(alignmentFor(col("a", "int", "id"))).toBe("start");
    expect(alignmentFor(col("a", "int", "account_id"))).toBe("start");
    expect(alignmentFor(col("a", "int", "gain"))).toBe("end");
    expect(alignmentFor(col("a", "decimal", "amount"))).toBe("end");
    expect(alignmentFor(col("a", "text", "country"))).toBe("start");
    expect(alignmentFor(col("a", "int", "weird"), ["a"])).toBe("start");
  });

  it("writes signs with a true minus", () => {
    expect(signedNumber("-3")).toBe("−3");
    expect(signedNumber("19", { plus: true })).toBe("+19");
    expect(signedNumber("0", { plus: true })).toBe("0");
  });
});

describe("copy", () => {
  it("copies exact values and distinguishes NULL from empty", () => {
    expect(copyText(int("9223372036854775807")).text).toBe("9223372036854775807");
    expect(tsvField({ t: "null" }).text).toBe("");
    expect(tsvField(text("")).text).toBe('""');
    expect(tsvField(text("a\tb")).text).toBe('"a\tb"');
    expect(tsvField(text('say "hi"')).text).toBe('"say ""hi"""');
    expect(tsvField(text("x", true)).incomplete).toBe(true);
  });

  it("builds a TSV for a selection, with and without headers", () => {
    const columns = [col("a", "text", "Country"), col("b", "int", "Gain")];
    const rows = [
      [text("Slovenia"), int("19")],
      [text("Austria"), int("-3")],
    ];
    const source = new GeneratedRows(2, (i) => rows[i] as Cell[]);
    const view = buildView(source, null, null);
    const bounds = boundsOf({ anchor: { row: 0, col: 0 }, focus: { row: 1, col: 1 } });
    expect(selectionToTsv(bounds, columns, source, view, { headers: false }).text).toBe(
      "Slovenia\t19\nAustria\t-3",
    );
    const withHeaders = selectionToTsv(bounds, columns, source, view, { headers: true });
    expect(withHeaders.text.split("\n")[0]).toBe("Country\tGain");
    expect(withHeaders.rows).toBe(2);
  });
});

describe("navigation", () => {
  const opts = { rows: 100, cols: 5, pageRows: 10, jump: false };
  it("moves by arrow, page, home and end, and never leaves the grid", () => {
    expect(moveFocus({ row: 0, col: 0 }, "ArrowUp", opts)).toEqual({ row: 0, col: 0 });
    expect(moveFocus({ row: 0, col: 4 }, "ArrowRight", opts)).toEqual({ row: 0, col: 4 });
    expect(moveFocus({ row: 5, col: 2 }, "PageDown", opts)).toEqual({ row: 15, col: 2 });
    expect(moveFocus({ row: 95, col: 2 }, "PageDown", opts)).toEqual({ row: 99, col: 2 });
    expect(moveFocus({ row: 5, col: 2 }, "Home", opts)).toEqual({ row: 5, col: 0 });
    expect(moveFocus({ row: 5, col: 2 }, "End", { ...opts, jump: true })).toEqual({
      row: 99,
      col: 4,
    });
  });
});

describe("sorting and filtering", () => {
  it("compares integers and decimals exactly, beyond double precision", () => {
    expect(compareDecimalStrings("9223372036854775807", "9223372036854775806")).toBe(1);
    expect(compareDecimalStrings("-1.50", "-1.5")).toBe(0);
    expect(compareDecimalStrings("-2", "1")).toBe(-1);
    expect(compareDecimalStrings("0.0000000000000000011", "0.000000000000000001")).toBe(1);
    expect(compareDecimalStrings("10", "9")).toBe(1);
    expect(compareDecimalStrings("-10", "-9")).toBe(-1);
  });

  it("cycles ascending, descending, off", () => {
    const a = nextSort(null, 1);
    expect(a).toEqual({ col: 1, direction: "asc" });
    const b = nextSort(a, 1);
    expect(b).toEqual({ col: 1, direction: "desc" });
    expect(nextSort(b, 1)).toBeNull();
    expect(nextSort(b, 2)).toEqual({ col: 2, direction: "asc" });
  });

  const data: Cell[][] = [[int("10")], [{ t: "null" }], [int("9")], [int("-4")]];
  const source = new GeneratedRows(data.length, (i) => data[i] as Cell[]);

  it("sorts loaded rows with NULL last in both directions", () => {
    expect(buildView(source, { col: 0, direction: "asc" }, null).order).toEqual([3, 2, 0, 1]);
    expect(buildView(source, { col: 0, direction: "desc" }, null).order).toEqual([0, 2, 3, 1]);
  });

  it("filters on the shown text", () => {
    expect(buildView(source, null, { text: "null", col: null }).order).toEqual([1]);
    expect(buildView(source, null, { text: "9", col: 0 }).order).toEqual([2]);
    expect(buildView(source, null, { text: "  ", col: null }).order).toBeNull();
  });
});

describe("prettyJson", () => {
  it("re-indents without touching numbers", () => {
    expect(prettyJson('{"id":9223372036854775807,"tags":["a","b"],"empty":{},"s":"a,b:{"}')).toBe(
      '{\n  "id": 9223372036854775807,\n  "tags": [\n    "a",\n    "b"\n  ],\n  "empty": {},\n  "s": "a,b:{"\n}',
    );
  });
  it("returns invalid input unchanged", () => {
    expect(prettyJson('{"a": [1,')).toBe('{"a": [1,');
  });
});
