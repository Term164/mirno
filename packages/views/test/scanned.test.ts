import type { Cell, ResultColumn } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { ScannedColumns } from "../src/format/infer";

const columns: ResultColumn[] = [{ id: "n", name: "n", type: "unknown", databaseType: "" }];
const int = (v: number): Cell => ({ t: "int", v: String(v) }) as Cell;

const table = (rows: Cell[][]) => {
  const source = {
    reads: 0,
    loadedCount: rows.length,
    rowAt(index: number) {
      source.reads += 1;
      return rows[index];
    },
  };
  return source;
};

describe("column types kept with the rows", () => {
  it("reads only the new rows when a page arrives", () => {
    const rows: Cell[][] = [[int(1)], [int(2)], [int(3)]];
    const source = table(rows);
    const types = new ScannedColumns();
    expect(types.read(columns, source)[0]?.type).toBe("int");
    expect(source.reads).toBe(3);
    rows.push([int(4)], [int(5)]);
    source.loadedCount = rows.length;
    types.read(columns, source);
    expect(source.reads).toBe(5);
  });

  it("starts again when the columns are replaced", () => {
    const source = table([[int(1)]]);
    const types = new ScannedColumns();
    types.read(columns, source);
    const other: ResultColumn[] = [{ id: "n", name: "n", type: "unknown", databaseType: "" }];
    expect(types.read(other, source)[0]?.type).toBe("int");
    expect(source.reads).toBe(2);
  });
});
