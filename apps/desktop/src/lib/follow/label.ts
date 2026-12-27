import { defaults, type CatalogTable, type Cell, type ResultColumn } from "@mirno/contracts";
import { displayCell } from "@mirno/views/plain";
import { keyOf } from "../table-look";

/** What a row goes by. */
export interface RowLabel {
  /** The values of its key. */
  readonly key: string;
  /** What people call it, such as a name or a title. */
  readonly name: string | null;
}

const { nameColumns, previewValues } = defaults.row;

const isEmpty = (cell: Cell | undefined): boolean =>
  !cell || cell.t === "null" || (cell.t === "text" && cell.v.trim() === "");

/** The value of each column of a row that may be shown, as text. Empty ones are left out. */
function valuesOf(
  table: CatalogTable,
  columns: readonly ResultColumn[],
  cells: readonly Cell[],
): Map<string, string> {
  const restricted = new Set(table.columns.filter((c) => c.restricted).map((c) => c.name));
  const values = new Map<string, string>();
  columns.forEach(({ name }, at) => {
    const cell = cells[at];
    if (cell && !isEmpty(cell) && !restricted.has(name)) values.set(name, displayCell(cell).text);
  });
  return values;
}

const nameColumn = (values: ReadonlyMap<string, string>, key: readonly string[]) =>
  nameColumns.find((name) => values.has(name) && !key.includes(name));

export function labelOf(
  table: CatalogTable,
  columns: readonly ResultColumn[],
  cells: readonly Cell[],
): RowLabel {
  const values = valuesOf(table, columns, cells);
  const key = keyOf(table);
  const name = nameColumn(values, key);
  return {
    key: key.flatMap((column) => values.get(column) ?? []).join(", "),
    name: name === undefined ? null : (values.get(name) ?? null),
  };
}

/**
 * A few more values, to tell rows apart. A foreign key says little as a number. `said` are columns
 * that the place already speaks for.
 */
export function previewOf(
  table: CatalogTable,
  columns: readonly ResultColumn[],
  cells: readonly Cell[],
  said: readonly string[],
): string[] {
  const values = valuesOf(table, columns, cells);
  const key = keyOf(table);
  const foreign = table.foreignKeys.flatMap(({ columns: names }) => names);
  const without = new Set([...key, ...foreign, ...said, nameColumn(values, key)]);
  return [...values]
    .filter(([column]) => !without.has(column))
    .slice(0, previewValues)
    .map(([, value]) => value);
}
