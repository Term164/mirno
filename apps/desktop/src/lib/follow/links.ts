import {
  defaults,
  type CatalogForeignKey,
  type CatalogTable,
  type Cell,
  type LinkSide,
  type ResultColumn,
  type RowLink,
} from "@mirno/contracts";
import { counted, inert } from "@mirno/views/plain";
import { incoming, referencedTable } from "../explorer/relations";
import { tableKey } from "../sql";
import { keyOf } from "../table-look";

/** A foreign key as seen from a row of one table, with the table at its other end. */
export interface Link {
  readonly id: string;
  readonly link: RowLink;
  readonly other: CatalogTable;
  /** The columns of the row that say which rows are at the other end. */
  readonly from: readonly string[];
  /** Why its rows are not read until someone asks, or null when that is quick. */
  readonly slow: string | null;
}

export interface Links {
  /** The rows this one points at. */
  readonly belongsTo: readonly Link[];
  /** The rows of other tables that point at this one. */
  readonly pointsHere: readonly Link[];
}

const { smallTableRows, tablesRead } = defaults.row;

/** Whether the rows of a table can be told apart, so that one of them can be gone to. */
export function canBeFollowed(table: CatalogTable): boolean {
  const key = table.columns.filter((column) => column.primaryKeyPosition !== null);
  return table.kind === "table" && key.length > 0 && !key.some((column) => column.restricted);
}

/** Without an index the database goes through every row of the table to find a few. */
function whySlow(table: CatalogTable, columns: readonly string[]): string | null {
  const wanted = new Set(columns);
  const starts = [keyOf(table), ...table.indexes.map((index) => index.columns)];
  if (
    starts.some(
      (names) =>
        names.slice(0, wanted.size).every((name) => wanted.has(name)) &&
        names.length >= wanted.size,
    )
  )
    return null;
  const rows = table.approximateRows;
  if (rows !== null && rows <= smallTableRows) return null;
  const size = rows === null ? "" : ` The table has about ${counted(rows, "row", "rows")}.`;
  return `${inert(columns.join(", "))} has no index, so this reads the whole table.${size}`;
}

function linkOf(
  side: LinkSide,
  from: CatalogTable,
  to: CatalogTable,
  key: CatalogForeignKey,
): Link {
  const link: RowLink = {
    side,
    table: { schema: from.schema, name: from.name },
    columns: key.columns,
    pointsAt: { schema: to.schema, name: to.name },
  };
  const id = [side, tableKey(from), ...key.columns, tableKey(to)].join("\n");
  return side === "belongsTo"
    ? { id, link, other: to, from: key.columns, slow: null }
    : { id, link, other: from, from: key.referencedColumns, slow: whySlow(from, key.columns) };
}

/** Why there is nothing at the other end of a link, although it was not looked for. */
export interface Nowhere {
  readonly kind: "empty" | "restricted";
  readonly columns: readonly string[];
}

/** A NULL points at nothing, and the value of a restricted column is not looked for. */
export function leadsNowhere(
  { from }: Link,
  table: CatalogTable,
  columns: readonly ResultColumn[],
  cells: readonly Cell[],
): Nowhere | null {
  const hidden = from.filter((name) =>
    table.columns.some((column) => column.restricted && column.name === name),
  );
  if (hidden.length > 0) return { kind: "restricted", columns: hidden };
  const empty = from.filter(
    (name) => cells[columns.findIndex((column) => column.name === name)]?.t === "null",
  );
  return empty.length > 0 ? { kind: "empty", columns: empty } : null;
}

/** Each foreign key once, by the columns that hold it. */
const once = (links: readonly Link[]): Link[] => [
  ...new Map(links.map((link) => [link.id, link])).values(),
];

/** Where a row of this table leads. What is quick to read comes first. */
export function linksOf(tables: readonly CatalogTable[], table: CatalogTable): Links {
  const belongsTo = table.foreignKeys.flatMap((key) => {
    const to = referencedTable(tables, table, key);
    return to ? [linkOf("belongsTo", table, to, key)] : [];
  });
  const pointsHere = incoming(tables, table)
    .map(({ from, to, key }) => linkOf("pointsHere", from, to, key))
    .sort((a, b) => Number(a.slow !== null) - Number(b.slow !== null));
  return { belongsTo: once(belongsTo), pointsHere: once(pointsHere) };
}

/** The links whose rows are read without being asked for, in the order they are read. */
export const readFirst = ({ belongsTo, pointsHere }: Links): Link[] =>
  [...belongsTo, ...pointsHere].filter((link) => link.slow === null).slice(0, tablesRead);
