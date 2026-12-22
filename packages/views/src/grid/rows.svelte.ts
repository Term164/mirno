import type { Cell, ResultPage } from "@mirno/contracts";
import { ScannedColumns } from "../format/infer";

/** Where the grid reads rows from. The grid never knows how rows arrive. */
export interface RowSource {
  /** Rows in the full result, including rows that have not been loaded yet. */
  readonly rowCount: number;
  /** Rows that can be read right now. */
  readonly loadedCount: number;
  /** Changes whenever loaded content changes, so views know to redraw. */
  readonly revision: number;
  rowAt(index: number): readonly Cell[] | undefined;
  /** Hint that rows in [first, end) are about to be shown. */
  ensure?(first: number, end: number): void;
  /** Present when the owner of the rows keeps the column scan, so every view shares it. */
  readonly types?: ScannedColumns;
}

/** Rows delivered as ordered pages, which is how the service streams a result. */
export class PagedRows implements RowSource {
  rowCount = $state(0);
  revision = $state(0);
  loadedCount = $state(0);
  readonly types = new ScannedColumns();

  readonly #pages = new Map<number, readonly (readonly Cell[])[]>();
  #firsts: number[] = [];

  /** Declares the total once the service reports it. Before that, it grows with each page. */
  setTotal(total: number): void {
    this.rowCount = total;
    this.revision += 1;
  }

  addPage(page: Pick<ResultPage, "firstRow" | "rows">): void {
    if (this.#pages.has(page.firstRow)) return;
    this.#pages.set(page.firstRow, page.rows);
    this.#firsts = [...this.#pages.keys()].sort((a, b) => a - b);
    this.loadedCount += page.rows.length;
    this.rowCount = Math.max(this.rowCount, page.firstRow + page.rows.length);
    this.revision += 1;
  }

  clear(): void {
    this.#pages.clear();
    this.#firsts = [];
    this.loadedCount = 0;
    this.rowCount = 0;
    this.revision += 1;
  }

  rowAt(index: number): readonly Cell[] | undefined {
    if (index < 0 || index >= this.rowCount) return undefined;
    // Last page that starts at or before the index.
    let lo = 0;
    let hi = this.#firsts.length - 1;
    while (lo <= hi) {
      const mid = (lo + hi) >> 1;
      if ((this.#firsts[mid] ?? 0) <= index) lo = mid + 1;
      else hi = mid - 1;
    }
    const first = this.#firsts[hi];
    if (first === undefined) return undefined;
    return this.#pages.get(first)?.[index - first];
  }
}

/** Deterministic rows made on demand. Used by tests and the component gallery. */
export class GeneratedRows implements RowSource {
  readonly rowCount: number;
  readonly revision = 0;
  readonly #make: (index: number) => readonly Cell[];

  constructor(rowCount: number, make: (index: number) => readonly Cell[]) {
    this.rowCount = rowCount;
    this.#make = make;
  }

  get loadedCount(): number {
    return this.rowCount;
  }

  rowAt(index: number): readonly Cell[] | undefined {
    return index >= 0 && index < this.rowCount ? this.#make(index) : undefined;
  }
}
