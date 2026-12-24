import type { SortDirection } from "./model";

/**
 * Lets a grid that holds only some rows of a table sort and filter all of them. The caller asks
 * the database and gives the grid the new rows. The grid then does neither itself.
 */
export interface WholeTable {
  readonly sort: { readonly column: string; readonly direction: SortDirection } | null;
  readonly filter: { readonly text: string; readonly column: string | null } | null;
  /** The columns that can be sorted by and searched. Masked values cannot. */
  readonly columns: readonly string[];
  /** Rows of the table before the first one here. */
  readonly offset: number;
  onSort(sort: WholeTable["sort"]): void;
  onFilter(filter: WholeTable["filter"]): void;
}
