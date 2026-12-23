import type { Cell, ResultColumn } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { buildChartModel } from "../src/chart/model";
import { ColumnTypeScanner } from "../src/format/infer";

const col = (id: string, type: ResultColumn["type"]): ResultColumn => ({
  id,
  name: id,
  type,
  databaseType: "",
});
const text = (v: string): Cell => ({ t: "text", v, truncated: false, bytes: v.length });
const source = (rows: Cell[][]) => ({ loadedCount: rows.length, rowAt: (i: number) => rows[i] });

describe("effective column types", () => {
  it("treats a text column as a date only when every non-null value is a full ISO date", () => {
    const scanner = new ColumnTypeScanner([col("w", "text")]);
    scanner.update(source([[text("2026-10-26")], [{ t: "null" }], [text("2026-11-02")]]));
    expect(scanner.types()).toEqual(["date"]);
    expect(scanner.demoted()).toEqual([]);
  });

  it("accepts full timestamps and a mix of dates and timestamps", () => {
    const scanner = new ColumnTypeScanner([col("w", "text")]);
    scanner.update(
      source([[text("2026-10-26 10:00:00")], [text("2026-11-02T10:00:00Z")], [text("2026-11-03")]]),
    );
    expect(scanner.types()).toEqual(["timestamp"]);
  });

  it("does not call partial dates or free text dates", () => {
    for (const value of ["2026-10", "26/10/2026", "last week", "2026-10-26 and more", ""]) {
      const scanner = new ColumnTypeScanner([col("w", "text")]);
      scanner.update(source([[text("2026-10-26")], [text(value)]]));
      expect(scanner.types()).toEqual(["text"]);
    }
  });

  it("calls an untyped column a number only when every non-null cell is numeric", () => {
    const numbers = new ColumnTypeScanner([col("n", "unknown")]);
    numbers.update(source([[{ t: "int", v: "1" }], [{ t: "null" }], [{ t: "float", v: "2.5" }]]));
    expect(numbers.types()).toEqual(["float"]);
    const mixed = new ColumnTypeScanner([col("n", "unknown")]);
    mixed.update(source([[{ t: "int", v: "1" }], [text("2")]]));
    expect(mixed.types()).toEqual(["unknown"]);
  });

  it("never changes a column that already has a real type", () => {
    const scanner = new ColumnTypeScanner([col("n", "int"), col("d", "date")]);
    scanner.update(source([[{ t: "int", v: "1" }, text("2026-01-01")]]));
    expect(scanner.types()).toEqual(["int", "date"]);
  });

  it("falls back and reports it when a later row breaks the rule", () => {
    const scanner = new ColumnTypeScanner([col("w", "text")]);
    const rows: Cell[][] = [[text("2026-10-26")], [text("2026-11-02")]];
    scanner.update(source(rows));
    expect(scanner.types()).toEqual(["date"]);
    rows.push([text("n/a")]);
    scanner.update(source(rows));
    expect(scanner.types()).toEqual(["text"]);
    expect(scanner.demoted()).toEqual(["w"]);
  });

  it("scans only rows it has not seen", () => {
    const scanner = new ColumnTypeScanner([col("n", "unknown")]);
    const rows: Cell[][] = [[{ t: "int", v: "1" }]];
    scanner.update(source(rows));
    let reads = 0;
    rows.push([{ t: "int", v: "2" }]);
    scanner.update({ loadedCount: 2, rowAt: (i) => (reads++, rows[i]) });
    expect(reads).toBe(1);
  });
});

describe("charts over computed columns", () => {
  const columns = [col("week_start", "text"), col("signups", "unknown")];
  const spec = {
    chart: "line",
    xColumnId: "week_start",
    yColumnId: "signups",
    title: "t",
    measure: "m",
  } as const;

  it("draws a line over ISO dates held in a text column", () => {
    const rows: Cell[][] = [
      [text("2026-11-02"), { t: "int", v: "7" }],
      [text("2026-10-26"), { t: "int", v: "5" }],
    ];
    const built = buildChartModel(spec, columns, rows);
    expect(built.kind).toBe("ok");
    if (built.kind === "ok") expect(built.model.categories).toEqual(["2026-10-26", "2026-11-02"]);
  });

  it("still refuses a line over text that is not dates, with a sentence", () => {
    const rows: Cell[][] = [
      [text("Slovenia"), { t: "int", v: "7" }],
      [text("Italy"), { t: "int", v: "5" }],
    ];
    const built = buildChartModel(spec, columns, rows);
    expect(built.kind).toBe("refused");
  });

  it("does not change the cells it was given", () => {
    const rows: Cell[][] = [[text("2026-11-02"), { t: "int", v: "7" }]];
    const before = JSON.stringify(rows);
    buildChartModel(spec, columns, rows);
    expect(JSON.stringify(rows)).toBe(before);
  });
});
