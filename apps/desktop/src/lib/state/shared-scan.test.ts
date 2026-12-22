import type { Cell, ResultColumn } from "@mirno/contracts";
import { PagedRows } from "@mirno/views";
import { describe, expect, it } from "vitest";

const columns: ResultColumn[] = [{ id: "n", name: "n", type: "unknown", databaseType: "" }];
const int = (v: number): Cell => ({ t: "int", v: String(v) });

describe("the column scan of a result", () => {
  it("is shared by every view of the rows and reads each row once", () => {
    const rows = new PagedRows();
    let reads = 0;
    const original = rows.rowAt.bind(rows);
    rows.rowAt = (index) => {
      reads += 1;
      return original(index);
    };
    rows.addPage({ firstRow: 0, rows: [[int(1)], [int(2)], [int(3)]] });
    expect(rows.types.read(columns, rows)[0]?.type).toBe("int");
    expect(reads).toBe(3);
    rows.addPage({ firstRow: 3, rows: [[int(4)], [int(5)]] });
    rows.types.read(columns, rows);
    rows.types.read(columns, rows);
    expect(reads).toBe(5);
  });
});
