import {
  toServiceError,
  type CatalogTable,
  type Cell,
  type FoundRows,
  type ResultColumn,
  type ResultId,
  type ServiceError,
} from "@mirno/contracts";
import { SvelteMap } from "svelte/reactivity";
import { labelOf, type RowLabel } from "./label";

/** What came of a read. */
export type Reading =
  | { readonly kind: "reading" }
  | { readonly kind: "read"; readonly found: FoundRows }
  | { readonly kind: "failed"; readonly message: string };

/** A row of a result that the service keeps, counted from zero. */
export interface RowPlace {
  readonly resultId: ResultId;
  readonly row: number;
}

/** A row and its columns, as they were read. */
export interface ShownRow {
  readonly columns: readonly ResultColumn[];
  readonly cells: readonly Cell[];
}

/** One row on the way, with what was read about it. It is kept only while its tab is open. */
export class RowStep {
  readonly table: CatalogTable;
  /** Where the service finds the row. */
  place: RowPlace;
  /** The row as another read had it, to show at once. */
  readonly #known: ShownRow | null;
  /** The row itself, read as a whole. */
  own = $state.raw<Reading | null>(null);
  /** The rows at the other end of each foreign key, by the id of the link. */
  readonly links = new SvelteMap<string, Reading>();
  /** Whether someone is reading about it now. */
  busy = false;

  constructor(table: CatalogTable, place: RowPlace, known: ShownRow | null) {
    this.table = table;
    this.place = place;
    this.#known = known;
  }

  /** The row, once anything is known of it. Null also when it is not in the table any more. */
  shown = $derived.by((): ShownRow | null => {
    if (this.own?.kind !== "read") return this.#known;
    const { columns, rows } = this.own.found;
    return rows[0] ? { columns, cells: rows[0] } : null;
  });

  label = $derived.by((): RowLabel =>
    this.shown
      ? labelOf(this.table, this.shown.columns, this.shown.cells)
      : { key: "", name: null },
  );

  /** The row was looked for and is not there. */
  gone = $derived(this.own?.kind === "read" && this.own.found.rows.length === 0);
}

export const failed = (error: unknown): Reading => {
  const { message }: ServiceError = toServiceError(error);
  return { kind: "failed", message };
};
