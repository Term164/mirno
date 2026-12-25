import type { Cell, ResultColumn, RowChange } from "@mirno/contracts";
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { exact, inert } from "../src/format/inert";
import { differsOnlyInSpaces, otherDifference, staysAsItIs } from "../src/format/review";
import {
  alignmentFor,
  copyText,
  displayCell,
  isMonoColumn,
  formatBytes,
  signedNumber,
  startsLikeFormula,
  tsvField,
  tsvHeader,
} from "../src/format/cell";
import {
  boundsOf,
  buildView,
  compareCells,
  compareDecimalStrings,
  moveFocus,
  nextSort,
  prettyJson,
  rowMatches,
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

  it("orders text by its exact value, not by the escapes drawn for control characters", () => {
    // The collator skips the bell, so "a<bell>c" sorts after "ab". Its drawn form would sort before.
    expect(compareCells(text("ab"), text("a\u0007c"))).toBeLessThan(0);
    expect(rowMatches([text("a\u0007c")], { text: "a\u0007c", col: null })).toBe(true);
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

describe("copy and spreadsheet formulas", () => {
  const columns = [col("a", "text", "=Name"), col("b", "int", "Gain"), col("c", "json", "Payload")];
  const rows: Cell[][] = [
    [text("=SUM(A1)"), int("-3"), { t: "json", v: "-1" }],
    [text("+1 555"), int("19"), { t: "json", v: '{"a":1}' }],
    [text("@home"), int("+7"), { t: "json", v: "[1]" }],
    [text("\tindent"), int("0"), { t: "json", v: "null" }],
    [text("-dash"), int("5"), { t: "json", v: "{}" }],
    [text("\rreturn"), int("6"), { t: "json", v: "{}" }],
    [text("plain"), int("1"), { t: "json", v: "{}" }],
  ];
  const source = new GeneratedRows(rows.length, (i) => rows[i] as Cell[]);
  const view = buildView(source, null, null);
  const all = boundsOf({ anchor: { row: 0, col: 0 }, focus: { row: rows.length - 1, col: 2 } });

  it("keeps normal copy exact and reports the formula risk", () => {
    const result = selectionToTsv(all, columns, source, view, { headers: false });
    expect(result.text.split("\n")[0]).toBe("=SUM(A1)\t-3\t-1");
    expect(result.text).toContain("@home\t+7");
    expect(result.formulaRisk).toBe(true);
  });

  it.each([
    "\n=1+1",
    " =1+1",
    "\u00a0@x",
    "\u200b-1",
    "\ufeff+1",
    "\uff1d1+1",
    "\uff201",
    "\u0000=1",
  ])("treats %j as a formula", (value) => {
    expect(tsvField(text(value)).risky).toBe(true);
    expect(tsvField(text(value), { spreadsheet: true }).text.replace(/^"/, "")).toMatch(/^'/);
    expect(tsvHeader(value).risky).toBe(true);
  });

  it.each([" plain", "a=b", "\u200bplain", ""])("does not treat %j as a formula", (value) => {
    expect(tsvField(text(value)).risky).toBe(false);
  });

  it("reports no risk when only typed numbers are negative", () => {
    const numbers = boundsOf({ anchor: { row: 0, col: 1 }, focus: { row: 2, col: 1 } });
    const result = selectionToTsv(numbers, columns, source, view, { headers: false });
    expect(result.text).toBe("-3\n19\n+7");
    expect(result.formulaRisk).toBe(false);
  });

  it("counts a risky header only when headers are copied", () => {
    const first = boundsOf({ anchor: { row: 6, col: 0 }, focus: { row: 6, col: 0 } });
    expect(selectionToTsv(first, columns, source, view, { headers: false }).formulaRisk).toBe(
      false,
    );
    expect(selectionToTsv(first, columns, source, view, { headers: true }).formulaRisk).toBe(true);
  });

  it("prefixes text, JSON and header fields for spreadsheets and leaves typed numbers alone", () => {
    const result = selectionToTsv(all, columns, source, view, { headers: true, spreadsheet: true });
    const lines = result.text.split("\n");
    expect(lines[0]).toBe("'=Name\tGain\tPayload");
    expect(lines[1]).toBe("'=SUM(A1)\t-3\t'-1");
    expect(lines[2]).toBe('\'+1 555\t19\t"{""a"":1}"');
    expect(lines[3]).toBe("'@home\t+7\t[1]");
    expect(result.text).toContain('"\'\tindent"\t0\tnull');
    expect(result.text).toContain('"\'\rreturn"\t6');
    expect(result.text).toContain("'-dash\t5\t{}");
    expect(result.text).toContain("plain\t1\t{}");
  });

  it("does not prefix NULL or the empty string marker", () => {
    const edge: Cell[][] = [[{ t: "null" }, text("")]];
    const one = new GeneratedRows(1, (i) => edge[i] as Cell[]);
    const bounds = boundsOf({ anchor: { row: 0, col: 0 }, focus: { row: 0, col: 1 } });
    const result = selectionToTsv(
      bounds,
      [col("a", "text", "a"), col("b", "text", "b")],
      one,
      buildView(one, null, null),
      {
        headers: false,
        spreadsheet: true,
      },
    );
    expect(result.text).toBe('\t""');
  });
});

describe("text from a database", () => {
  it("shows control and bidirectional characters as escapes", () => {
    expect(inert("a\u202eb")).toBe("a\\u{202e}b");
    expect(inert("tab\there")).toBe("tab\there");
    expect(inert("bell\u0007")).toBe("bell\\u{7}");
    expect(inert("<script>x</script>")).toBe("<script>x</script>");
    expect(inert("\u{1f30a} Žiga 日本語")).toBe("\u{1f30a} Žiga 日本語");
  });

  it("is escaped in the displayed text of a cell and left exact for copying", () => {
    const spoof: Cell = { t: "text", v: "ok\u202egpj.exe", truncated: false, bytes: 12 };
    expect(displayCell(spoof).text).toBe("ok\\u{202e}gpj.exe");
    expect(copyText(spoof).text).toBe("ok\u202egpj.exe");
    expect(displayCell({ t: "json", v: '["\u202e"]' }).text).toBe('["\\u{202e}"]');
    expect(displayCell({ t: "unsupported", type: "x\u202ey" }).text).toBe(
      "unsupported x\\u{202e}y",
    );
  });
});

describe("monospace columns", () => {
  it("sets identifiers and code-like types in the monospace face", () => {
    expect(isMonoColumn(col("a", "uuid"))).toBe(true);
    expect(isMonoColumn(col("a", "timestamp"))).toBe(true);
    expect(isMonoColumn(col("a", "int", "account_id"))).toBe(true);
    expect(isMonoColumn(col("a", "text", "country"))).toBe(false);
  });
});

describe("values that a person compares", () => {
  it("shows every character that a font would not draw", () => {
    const texts = [
      "bob",
      "bob\u200b",
      "bob\u00ad",
      "bob\u200d",
      "bob\ufe0f",
      "b\u00a0ob",
      "bob\u3164",
    ];
    const shown = texts.map(exact);
    expect(new Set(shown).size).toBe(texts.length);
    expect(shown.join("")).toMatch(/^[ -~]*$/);
    // A family is one picture in an ordinary cell, and is taken apart only here.
    expect(inert("👩‍👧")).toBe("👩‍👧");
  });

  it("says when only spaces differ", () => {
    const row = (before: string, after: string): RowChange => {
      const cell = (v: string) => ({ t: "text" as const, v, truncated: false, bytes: v.length });
      return {
        key: [],
        before: [{ column: "name", value: cell(before) }],
        after: [{ column: "name", value: cell(after) }],
        alsoChanged: [],
      };
    };
    expect(differsOnlyInSpaces(row("bob", "bob "), "name")).toBe(true);
    expect(differsOnlyInSpaces(row("a b", "a\nb"), "name")).toBe(true);
    expect(differsOnlyInSpaces(row("bob", "rob"), "name")).toBe(false);
    expect(differsOnlyInSpaces(row("bob", "bob"), "name")).toBe(false);
  });

  it("knows a value that stays as it is, but not when the value is cut short", () => {
    const row = (before: Cell, after: Cell): RowChange => ({
      key: [],
      before: [{ column: "name", value: before }],
      after: [{ column: "name", value: after }],
      alsoChanged: [],
    });
    const text = (v: string, truncated = false): Cell => ({ t: "text", v, truncated, bytes: 9 });
    expect(staysAsItIs(row(text("bob"), text("bob")), "name")).toBe(true);
    expect(staysAsItIs(row({ t: "null" }, { t: "null" }), "name")).toBe(true);
    expect(staysAsItIs(row(text("bob"), text("rob")), "name")).toBe(false);
    expect(staysAsItIs(row({ t: "null" }, text("")), "name")).toBe(false);
    expect(staysAsItIs(row(text("bob", true), text("bob", true)), "name")).toBe(false);
  });

  it("names what differs outside the shown values, or says that something does", () => {
    const text = (v: string): Cell => ({ t: "text", v, truncated: false, bytes: v.length });
    const row = (after: string | null, alsoChanged: string[]): RowChange => ({
      key: [],
      before: [{ column: "name", value: text("bob") }],
      after: after === null ? [] : [{ column: "name", value: text(after) }],
      alsoChanged,
    });
    expect(otherDifference(row("bob", ["note", "seats"]), "Another")).toBe(
      "Also changed: note, seats",
    );
    expect(otherDifference(row("rob", ["note"]), "Another")).toBe("Also changed: note");
    expect(otherDifference(row("bob", []), "Another")).toBe("Another");
    expect(otherDifference(row("rob", []), "Another")).toBeNull();
    expect(otherDifference(row(null, []), "Another")).toBeNull();
  });
});

describe("text that a spreadsheet would run", () => {
  it("is found behind the same characters as in the files the service writes", () => {
    const file = new URL("../../../tests/shared/skipped-characters.json", import.meta.url);
    const ranges = JSON.parse(readFileSync(file, "utf8")) as [number, number][];
    const wrong: number[] = [];
    for (let code = 0; code <= 0x10ffff; code += 1) {
      if (code >= 0xd800 && code <= 0xdfff) continue;
      const char = String.fromCodePoint(code);
      const skipped =
        startsLikeFormula(`${char}=`) && !/[=+\-@\uff1d\uff0b\uff0d\uff20]/.test(char);
      if (skipped !== ranges.some(([first, last]) => code >= first && code <= last))
        wrong.push(code);
    }
    expect(wrong).toEqual([]);
  });
});
