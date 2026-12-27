import { defaults, type ResultColumn } from "@mirno/contracts";
import {
  CANNOT_SORT,
  filterAnnouncement,
  scopeLabel,
  scopeText,
  sortAnnouncement,
} from "./announce";
import type { Announcer } from "./announcer.svelte";
import { nextSort, type FilterState, type SortDirection, type SortState } from "./model";
import type { RowSource } from "./rows.svelte";
import type { WholeTable } from "./whole";

/** What a grid says about its rows, which depends on who sorts and filters them. */
export interface ArrangementWords {
  /** Names the toolbar. */
  readonly rows: string;
  readonly filter: string;
  /** What a click on a column sorts. */
  readonly sorts: string;
  readonly copy: string;
  readonly exports: string;
  /** What has more rows than a file of these, when something has. */
  readonly rest: (truncated: boolean) => "query" | "table" | null;
}

/** Which rows a grid shows and in what order. */
export interface Arrangement {
  readonly words: ArrangementWords;
  /** How the rows are sorted, whoever did it. */
  readonly sort: SortState | null;
  /** What is left for the grid to do with the rows it was given. */
  readonly here: { readonly sort: SortState | null; readonly filter: FilterState | null };
  /** Rows before the first one of the grid. */
  readonly offset: number;
  /** What the filter field and the column next to it hold. */
  filterInput: string;
  filterColumn: number | null;
  /** The filter field holds something that was not looked for yet. */
  readonly waits: boolean;
  canFilter(column: ResultColumn): boolean;
  /** Without a direction it goes on to the next one. */
  sortBy(col: number, direction?: SortDirection): void;
  clearSort(): void;
  /** The text in the filter field changed. */
  typed(): void;
  /** Looks for what is in the filter field now. */
  search(): void;
  clearFilter(): void;
  /** Starts over with the columns of another result. */
  reset(): void;
  /** Which rows these are: in a few words when that needs any, and in full. */
  scope(source: RowSource, truncated: boolean, count: number): Scope;
  stop(): void;
}

export interface Scope {
  readonly label: string | null;
  readonly full: string | undefined;
}

/** The rows of a result. The grid sorts and filters what is loaded, and the query stays as it is. */
export class LoadedRows implements Arrangement {
  readonly words: ArrangementWords = {
    rows: "Loaded rows",
    filter: "Filter loaded rows",
    sorts: "loaded rows",
    copy: "Copy table",
    exports:
      "Saves every row as the query returned it. Sorting, filters and edits here are left out.",
    rest: (truncated) => (truncated ? "query" : null),
  };
  readonly offset = 0;
  readonly waits = false;

  sort = $state<SortState | null>(null);
  filterInput = $state("");
  filterColumn = $state<number | null>(null);
  /** The text that is filtered by. It follows the field when a person stops typing. */
  #applied = $state("");
  #timer: ReturnType<typeof setTimeout> | undefined;

  readonly #columns: () => readonly ResultColumn[];
  readonly #announcer: Announcer;

  constructor(columns: () => readonly ResultColumn[], announcer: Announcer) {
    this.#columns = columns;
    this.#announcer = announcer;
  }

  here = $derived({
    sort: this.sort,
    filter: this.#applied.trim() === "" ? null : { text: this.#applied, col: this.filterColumn },
  });

  canFilter(): boolean {
    return true;
  }

  sortBy(col: number, direction?: SortDirection): void {
    this.sort = direction ? { col, direction } : nextSort(this.sort, col);
    this.#announcer.say(sortAnnouncement(this.sort, this.#columns()[col]?.name ?? "column"));
  }

  clearSort(): void {
    this.sort = null;
    this.#announcer.say(sortAnnouncement(null, ""));
  }

  typed(): void {
    clearTimeout(this.#timer);
    this.#timer = setTimeout(() => {
      this.search();
      if (!this.here.filter) this.#announcer.say(filterAnnouncement("", 0, 0));
    }, defaults.grid.filterDelayMs);
  }

  search(): void {
    clearTimeout(this.#timer);
    this.#applied = this.filterInput;
  }

  clearFilter(): void {
    this.filterInput = "";
    this.search();
    this.#announcer.say(filterAnnouncement("", 0, 0));
  }

  reset(): void {
    this.sort = null;
    this.filterInput = "";
    this.filterColumn = null;
    this.search();
  }

  scope(source: RowSource, truncated: boolean, count: number): Scope {
    return {
      label: scopeLabel(source, truncated, this.here.filter ? count : null),
      full: scopeText(source, truncated),
    };
  }

  stop(): void {
    clearTimeout(this.#timer);
  }
}

/** Some rows of a table. The database sorts and filters all of it and sends other rows. */
export class PartOfTable implements Arrangement {
  readonly words: ArrangementWords = {
    rows: "Table",
    filter: "Filter the table",
    sorts: "the table",
    copy: "Copy rows",
    exports: "Saves the rows shown here. Edits are left out.",
    rest: () => "table",
  };
  readonly here = { sort: null, filter: null };

  filterInput = $state("");
  filterColumn = $state<number | null>(null);

  /** The table, while the rows are a part of one. */
  readonly #table: () => WholeTable | undefined;
  readonly #columns: () => readonly ResultColumn[];
  readonly #announcer: Announcer;

  constructor(
    table: () => WholeTable | undefined,
    columns: () => readonly ResultColumn[],
    announcer: Announcer,
  ) {
    this.#table = table;
    this.#columns = columns;
    this.#announcer = announcer;
  }

  get offset(): number {
    return this.#table()?.offset ?? 0;
  }

  get sort(): SortState | null {
    const sort = this.#table()?.sort;
    const col = sort ? this.#position(sort.column) : null;
    return sort && col !== null ? { col, direction: sort.direction } : null;
  }

  get waits(): boolean {
    return this.filterInput.trim() !== (this.#table()?.filter?.text ?? "");
  }

  #position(name: string): number | null {
    const at = this.#columns().findIndex((column) => column.name === name);
    return at < 0 ? null : at;
  }

  canFilter(column: ResultColumn): boolean {
    return this.#table()?.columns.includes(column.name) ?? false;
  }

  sortBy(col: number, direction?: SortDirection): void {
    const column = this.#columns()[col];
    if (!column || !this.canFilter(column)) {
      this.#announcer.say(CANNOT_SORT);
      return;
    }
    const next = direction ? { col, direction } : nextSort(this.sort, col);
    this.#table()?.onSort(next && { column: column.name, direction: next.direction });
  }

  clearSort(): void {
    if (this.sort) this.#table()?.onSort(null);
  }

  /** Every key would be a query of the whole table, so only an emptied field asks at once. */
  typed(): void {
    if (this.filterInput === "") this.search();
  }

  search(): void {
    const table = this.#table();
    if (!table) return;
    const text = this.filterInput.trim();
    const column =
      this.filterColumn === null ? null : (this.#columns()[this.filterColumn]?.name ?? null);
    const now = table.filter;
    if (text === (now?.text ?? "") && (text === "" || column === now?.column)) return;
    table.onFilter(text === "" ? null : { text, column });
  }

  clearFilter(): void {
    this.filterInput = "";
    this.search();
  }

  /** Other rows come with the filter they were asked for. */
  reset(): void {
    const filter = this.#table()?.filter;
    this.filterInput = filter?.text ?? "";
    this.filterColumn = filter?.column ? this.#position(filter.column) : null;
  }

  /** The caller says below the grid which rows these are. */
  scope(): Scope {
    return { label: null, full: undefined };
  }

  stop(): void {}
}
