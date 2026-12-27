import {
  defaults,
  type CatalogColumn,
  type CatalogTable,
  type Dialect,
  type QueryParam,
} from "@mirno/contracts";
import { formatCount, quoteIdentifier } from "@mirno/views/plain";

export type Direction = "asc" | "desc";

/** Which rows of one table a tab shows. The database does the sorting and the filtering. */
export interface TableLook {
  /** Only rows with this text in them, in one column or in any. */
  filter: { text: string; column: string | null } | null;
  order: { column: string; direction: Direction } | null;
  offset: number;
  limit: number;
}

/** A statement as a run sends it. */
export interface LookStatement {
  sql: string;
  params: QueryParam[];
}

export interface TableTab {
  table: CatalogTable;
  look: TableLook;
}

export const FIRST_LOOK: TableLook = {
  filter: null,
  order: null,
  offset: 0,
  limit: defaults.explorer.previewRows,
};

/** Stands before a `%` or `_` that is meant as itself. A backslash means different things to each. */
const ESCAPE = "!";
const BINARY_TYPE = /blob|binary|bytea/i;

const pattern = (text: string): string => `%${text.replace(/[!%_]/g, `${ESCAPE}$&`)}%`;

/** The text of a pattern, or null for a pattern that was not made here. */
function textOf(made: string): string | null {
  const text = made.slice(1, -1).replace(/!([!%_])/g, "$1");
  return pattern(text) === made ? text : null;
}

/** Masked values can be shown but not asked about, and bytes are no text. */
const searchable = (table: CatalogTable): CatalogColumn[] =>
  table.columns.filter((column) => !column.restricted && !BINARY_TYPE.test(column.databaseType));

/** The columns of the primary key, in its order. */
export const keyOf = (table: CatalogTable): string[] =>
  table.columns
    .filter((column) => column.primaryKeyPosition !== null)
    .sort((a, b) => (a.primaryKeyPosition ?? 0) - (b.primaryKeyPosition ?? 0))
    .map((column) => column.name);

/** Without a key nothing fixes the order of the rows, so two pages can share some or miss some. */
export const hasStableOrder = (table: CatalogTable): boolean => keyOf(table).length > 0;

/** SQLite exposes the logical schema as main, so it is left out there. */
function head(dialect: Dialect, table: CatalogTable): string {
  const name = quoteIdentifier(dialect, table.name);
  const from = dialect === "sqlite" ? name : `${quoteIdentifier(dialect, table.schema)}.${name}`;
  return `SELECT ${columnsOf(dialect, table)}\nFROM ${from}`;
}

/**
 * SQLite masks a restricted column. A server refuses the whole statement, because the account has
 * no right to that column, so there the others are named. MySQL leaves it out of the columns.
 */
function columnsOf(dialect: Dialect, table: CatalogTable): string {
  const open = table.columns.filter((column) => !column.restricted);
  return dialect === "sqlite" || !table.hasRestrictedColumns || open.length === 0
    ? "*"
    : open.map((column) => quoteIdentifier(dialect, column.name)).join(", ");
}

function contains(dialect: Dialect, column: string): string {
  const name = quoteIdentifier(dialect, column);
  switch (dialect) {
    case "postgres":
      return `CAST(${name} AS text) ILIKE $1 ESCAPE '${ESCAPE}'`;
    case "mysql":
      return `CAST(${name} AS CHAR) LIKE ? ESCAPE '${ESCAPE}'`;
    case "sqlite":
      return `CAST(${name} AS TEXT) LIKE ?1 ESCAPE '${ESCAPE}'`;
  }
}

/** How many columns a filter reads. Each is one line of the statement. */
const filtered = (table: CatalogTable, column: string | null): CatalogColumn[] =>
  searchable(table).filter((one) => column === null || one.name === column);

function where(dialect: Dialect, table: CatalogTable, column: string | null): string {
  const tests = filtered(table, column).map((one) => contains(dialect, one.name));
  return `\nWHERE ${tests.join("\n   OR ")}`;
}

/**
 * A chosen order is spelled out, so it can be told from the order the key gives anyway. The key
 * comes last, so rows that sort the same keep their places from page to page.
 */
function orderBy(dialect: Dialect, table: CatalogTable, order: TableLook["order"]): string {
  const parts = order
    ? [`${quoteIdentifier(dialect, order.column)}${order.direction === "desc" ? " DESC" : " ASC"}`]
    : [];
  for (const name of keyOf(table))
    if (name !== order?.column) parts.push(quoteIdentifier(dialect, name));
  return parts.length === 0 ? "" : `\nORDER BY ${parts.join(", ")}`;
}

const page = ({ limit, offset }: TableLook): string =>
  `\nLIMIT ${limit}${offset > 0 ? ` OFFSET ${offset}` : ""}`;

/** The statement that reads these rows, for a person to read too. */
export function writeLook(dialect: Dialect, table: CatalogTable, look: TableLook): LookStatement {
  const { filter } = look;
  const params: QueryParam[] = [];
  if (filter) {
    const value = pattern(filter.text);
    // MySQL has no numbered placeholders, so each column takes the value again.
    const times = dialect === "mysql" ? filtered(table, filter.column).length : 1;
    for (let index = 0; index < times; index += 1)
      params.push({
        label: `Parameter ${index + 1}`,
        type: "text",
        value: {
          t: "text",
          v: value,
          truncated: false,
          bytes: new TextEncoder().encode(value).length,
        },
      });
  }
  return {
    sql: `${head(dialect, table)}${filter ? where(dialect, table, filter.column) : ""}${orderBy(dialect, table, look.order)}${page(look)}`,
    params,
  };
}

function readFilter(
  dialect: Dialect,
  table: CatalogTable,
  rest: string,
  params: readonly QueryParam[],
): { filter: TableLook["filter"]; rest: string } | null {
  if (!rest.startsWith("\nWHERE ")) return { filter: null, rest };
  const value = params[0]?.value;
  const text = value?.t === "text" ? textOf(value.v) : null;
  if (text === null) return null;
  for (const column of [null, ...searchable(table).map((one) => one.name)]) {
    const clause = where(dialect, table, column);
    if (rest.startsWith(`${clause}\n`)) {
      const { length } = filtered(table, column);
      const same = params.slice(0, dialect === "mysql" ? length : 1);
      if (same.some((param) => param.value?.t !== "text" || param.value.v !== pattern(text)))
        return null;
      return { filter: { text, column }, rest: rest.slice(clause.length) };
    }
  }
  return null;
}

const PAGE = /^\nLIMIT ([1-9]\d*)(?: OFFSET ([1-9]\d*))?;?\s*$/;

/**
 * The look a statement was written for, or null for any other statement. Nothing is parsed: the
 * text has to be what `writeLook` makes, so a statement that a person changed is theirs. A tab
 * needs to keep nothing but its SQL that way, and is the same after a restart.
 */
export function readLook(
  dialect: Dialect,
  tables: readonly CatalogTable[],
  { sql, params }: { sql: string; params: readonly QueryParam[] },
): TableTab | null {
  const table = tables.find((one) => sql.startsWith(`${head(dialect, one)}\n`));
  if (!table) return null;
  const found = readFilter(dialect, table, sql.slice(head(dialect, table).length), params);
  if (!found) return null;
  const orders: TableLook["order"][] = [
    null,
    ...sortable(table).flatMap((column) => [
      { column, direction: "asc" as const },
      { column, direction: "desc" as const },
    ]),
  ];
  for (const order of orders) {
    const clause = orderBy(dialect, table, order);
    const numbers = found.rest.startsWith(clause)
      ? PAGE.exec(found.rest.slice(clause.length))
      : null;
    if (!numbers) continue;
    const look = {
      filter: found.filter,
      order,
      limit: Number(numbers[1]),
      offset: Number(numbers[2] ?? 0),
    };
    return { table, look };
  }
  return null;
}

/** The columns the database may sort by. */
export const sortable = (table: CatalogTable): string[] =>
  table.columns.filter((column) => !column.restricted).map((column) => column.name);

/** Whether the rows that are here are not all of the table, so sorting them alone would mislead. */
export function isPart(look: TableLook, shown: { rows: number; truncated: boolean }): boolean {
  return (
    look.filter !== null ||
    look.order !== null ||
    look.offset > 0 ||
    shown.truncated ||
    shown.rows >= look.limit
  );
}

export interface Pager {
  text: string;
  previous: TableLook | null;
  next: TableLook | null;
  /** The same rows without pages, when they fit in one result. */
  all: TableLook | null;
}

/** What stands below the rows of a table that is not shown as a whole. */
export function pagerOf(
  { table, look }: TableTab,
  shown: { rows: number; truncated: boolean },
): Pager {
  const { rows } = shown;
  const more = shown.truncated || rows >= look.limit;
  const end = look.offset + rows;
  const about = table.approximateRows;
  const matching = look.filter ? "matching rows" : "rows";
  const total =
    look.filter === null && about !== null && about > end ? ` of about ${formatCount(about)}` : "";
  const range = `${formatCount(look.offset + 1)} to ${formatCount(end)}`;
  // A full page can also be the last one.
  const unknown = shown.truncated ? ". There are more" : ". There may be more";
  let text: string;
  if (rows === 0) text = look.offset > 0 ? "No more rows" : `No ${matching}`;
  else if (look.offset === 0 && !more)
    text = rows === 1 ? `1 ${matching.slice(0, -1)}` : `All ${formatCount(rows)} ${matching}`;
  else
    text = `${look.filter ? "Matching rows" : "Rows"} ${range}${more ? total : ""}${more && total === "" ? unknown : ""}`;
  const { maxRows } = defaults.limits.manual;
  const fits = more && !shown.truncated && look.limit < maxRows && about !== null;
  return {
    text,
    previous:
      look.offset > 0 ? { ...look, offset: Math.max(0, look.offset - pageSize(look)) } : null,
    // A page that stopped at the size limit is shorter than asked for. The next one starts after it.
    next: more && rows > 0 ? { ...look, offset: end } : null,
    all: fits && about <= maxRows ? { ...look, offset: 0, limit: maxRows } : null,
  };
}

const pageSize = (look: TableLook): number => Math.min(look.limit, defaults.explorer.previewRows);
