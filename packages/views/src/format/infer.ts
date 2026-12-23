import type { Cell, ColumnType, ResultColumn } from "@mirno/contracts";

const DATE = /^\d{4}-\d{2}-\d{2}$/;
const TIMESTAMP = /^\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}(:\d{2}(\.\d+)?)?(Z|[+-]\d{2}:?\d{2})?$/;

interface Source {
  readonly loadedCount: number;
  rowAt(index: number): readonly Cell[] | undefined;
}

interface State {
  candidate: boolean;
  numeric: boolean;
  float: boolean;
  decimal: boolean;
  date: boolean;
  stamp: boolean;
  text: boolean;
  seen: number;
  inferred: boolean;
  demoted: boolean;
}

/**
 * Databases such as SQLite give computed columns no type. What a column holds is then read from
 * the values loaded so far: a number only when every non-null cell is numeric, a date or timestamp
 * only when every non-null value is a full ISO date or timestamp. Columns with a real type are never
 * changed, and the stored cells are never converted. This is for presentation only.
 *
 * The scanner remembers how far it has read, so new pages cost only the new rows. When a later row
 * breaks the rule the column falls back to its declared type and `demoted` names it.
 */
export class ColumnTypeScanner {
  readonly #columns: readonly ResultColumn[];
  readonly #state: State[];
  #next = 0;

  constructor(columns: readonly ResultColumn[]) {
    this.#columns = columns;
    this.#state = columns.map((c) => ({
      candidate: c.type === "unknown" || c.type === "text",
      numeric: true,
      float: false,
      decimal: false,
      date: true,
      stamp: true,
      text: true,
      seen: 0,
      inferred: false,
      demoted: false,
    }));
  }

  update(source: Source): void {
    const active = this.#state
      .map((s, i) => (s.candidate && (s.numeric || s.date || s.stamp || s.text) ? i : -1))
      .filter((i) => i >= 0);
    const end = source.loadedCount;
    for (; this.#next < end; this.#next += 1) {
      const row = source.rowAt(this.#next);
      if (!row) break;
      for (const i of active) this.#observe(this.#state[i] as State, row[i]);
    }
    for (const [i, state] of this.#state.entries()) {
      if (!state.candidate) continue;
      const now = this.#effective(i) !== this.#columns[i]?.type;
      if (state.inferred && !now) state.demoted = true;
      state.inferred = now;
    }
  }

  #observe(state: State, cell: Cell | undefined): void {
    if (!cell || cell.t === "null") return;
    state.seen += 1;
    if (cell.t === "int" || cell.t === "decimal" || cell.t === "float") {
      if (cell.t === "float") state.float = true;
      if (cell.t === "decimal") state.decimal = true;
    } else state.numeric = false;
    if (cell.t !== "text") state.text = false;
    if (cell.t === "text") {
      if (!DATE.test(cell.v)) state.date = false;
      if (!DATE.test(cell.v) && !TIMESTAMP.test(cell.v)) state.stamp = false;
    } else {
      state.date = false;
      state.stamp = false;
    }
  }

  #effective(index: number): ColumnType {
    const declared = this.#columns[index]?.type ?? "unknown";
    const s = this.#state[index];
    if (!s || !s.candidate || s.seen === 0) return declared;
    if (s.numeric) return s.float ? "float" : s.decimal ? "decimal" : "int";
    if (s.date) return "date";
    if (s.stamp) return "timestamp";
    return s.text ? "text" : declared;
  }

  types(): ColumnType[] {
    return this.#columns.map((_, i) => this.#effective(i));
  }

  /** Columns that were read as a number or date earlier and no longer are. */
  demoted(): string[] {
    return this.#columns.filter((_, i) => this.#state[i]?.demoted).map((c) => c.name);
  }

  /** The columns with their effective types, for code that reads `column.type`. */
  columns(): ResultColumn[] {
    const types = this.types();
    return this.#columns.map((c, i) =>
      types[i] === c.type ? c : { ...c, type: types[i] ?? c.type },
    );
  }
}

/**
 * One scanner for one result, kept next to its rows. Asking again after a page arrived reads only
 * the new rows. A different column list means a different result, so the scan starts over.
 */
export class ScannedColumns {
  #scanner: ColumnTypeScanner | null = null;
  #columns: readonly ResultColumn[] | null = null;

  read(columns: readonly ResultColumn[], source: Source): ResultColumn[] {
    if (!this.#scanner || this.#columns !== columns) {
      this.#scanner = new ColumnTypeScanner(columns);
      this.#columns = columns;
    }
    this.#scanner.update(source);
    return this.#scanner.columns();
  }

  /** Columns that were read as a number or date earlier and no longer are. */
  demoted(): string[] {
    return this.#scanner?.demoted() ?? [];
  }
}
