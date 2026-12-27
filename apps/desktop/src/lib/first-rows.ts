import type { Cell } from "@mirno/contracts";
import type { RowSource } from "@mirno/views";

/** The first rows loaded so far, as plain arrays. Read again whenever a page arrives. */
export function firstRows(source: RowSource, limit: number): Cell[][] {
  void source.revision;
  const rows: Cell[][] = [];
  for (let at = 0; at < Math.min(source.rowCount, limit); at += 1) {
    const row = source.rowAt(at);
    if (row) rows.push([...row]);
  }
  return rows;
}
