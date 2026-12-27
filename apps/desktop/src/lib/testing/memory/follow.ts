import {
  defaults,
  type CatalogTable,
  type Cell,
  type Connection,
  type FoundRows,
  type ResultColumn,
  type RowLink,
  type TableRef,
} from "@mirno/contracts";
import { quoteIdentifier } from "@mirno/views/plain";
import { referencedTable } from "../../explorer/relations";
import { tableKey } from "../../sql";
import type { Dataset } from "../lumen";
import { MadeRows } from "../made-rows";
import { keptPages, primaryKeyOf, rowsGone, shownBy, spelled, tableOf } from "./edits";
import { disconnected, Failure } from "./failure";
import type { MemoryState } from "./state";

/** Rows of one table, by the values that some of its columns have. */
export interface Wanted {
  table: CatalogTable;
  values: { column: string; cell: Cell }[];
}

/** What a result of followed rows is about. */
export interface FoundResult {
  connection: Connection;
  table: CatalogTable;
  columns: ResultColumn[];
}

const refused = (message: string) => new Failure({ code: "CAPABILITY_DISABLED", message });

const noSuchLink = () =>
  new Failure({
    code: "NOT_FOUND",
    message: "The database has no such foreign key any more. Refresh the schema in the Explorer.",
  });

/** The table a result shows, when each row can be found again by its key. */
function originOf(state: MemoryState, resultId: string): FoundResult | null {
  const found = state.found.get(resultId);
  if (found) return found;
  const { version, connection } = shownBy(state, resultId);
  const table = tableOf(state, version.sql);
  const columns = version.result?.columns ?? [];
  const key = table?.kind === "table" ? primaryKeyOf(table) : [];
  const shown = key.every(({ name }) => columns.some((column) => column.name === name));
  return table && key.length > 0 && shown ? { connection, table, columns } : null;
}

export function rowsOf(state: MemoryState, resultId: string): TableRef | null {
  const table = originOf(state, resultId)?.table;
  return table ? { schema: table.schema, name: table.name } : null;
}

const textOf = (cell: Cell | undefined): string | null =>
  cell && "v" in cell ? String(cell.v) : null;

/** The rows of a table that have these values. */
export function rowsWith(state: MemoryState, { table, values }: Wanted): Dataset {
  const data = new MadeRows(state.tables, state.options.accountRows).of(table);
  const at = values.map(({ column }) => data.columns.findIndex(({ name }) => name === column));
  return {
    ...data,
    rows: data.rows.filter((row) =>
      values.every(({ cell }, k) => textOf(row[at[k] ?? -1]) === textOf(cell)),
    ),
  };
}

/** One row as a whole, or the rows at the other end of a foreign key. The parity check compares. */
export function followRow(
  state: MemoryState,
  resultId: string,
  index: number,
  link: RowLink | null,
): FoundRows {
  const pages = keptPages(state, resultId);
  const origin = originOf(state, resultId);
  if (!origin) throw refused("Mirno cannot tell which row of a table this is.");
  const { connection, table, columns } = origin;
  const cells = pages.flat()[index];
  if (!cells) throw rowsGone();
  if (connection.status.kind !== "connected") throw new Failure(disconnected(connection));

  const valueOf = (name: string): Cell => {
    if (table.columns.some((column) => column.name === name && column.restricted))
      throw refused(`${name} is a restricted column, so Mirno does not look for its value.`);
    const cell = cells[columns.findIndex((column) => column.name === name)];
    const message = cell
      ? `This row has no value in ${name}.`
      : `The row was read without ${name}.`;
    if (!cell || cell.t === "null") throw new Failure({ code: "INVALID_REQUEST", message });
    return cell;
  };

  let wanted: Wanted;
  if (link) {
    const here = link.side === "belongsTo" ? link.table : link.pointsAt;
    const there = link.side === "belongsTo" ? link.pointsAt : link.table;
    const find = (named: TableRef) => state.tables.find((one) => tableKey(one) === tableKey(named));
    const [holder, other] = [find(link.table), find(there)];
    const key = holder?.foreignKeys.find((one) => {
      const target = referencedTable(state.tables, holder, one);
      return (
        one.columns.join("\n") === link.columns.join("\n") &&
        target !== null &&
        tableKey(target) === tableKey(link.pointsAt)
      );
    });
    if (!key || !other || tableKey(here) !== tableKey(table)) throw noSuchLink();
    const [from, to] =
      link.side === "belongsTo"
        ? [key.columns, key.referencedColumns]
        : [key.referencedColumns, key.columns];
    wanted = {
      table: other,
      values: from.map((name, k) => ({ column: to[k] ?? "", cell: valueOf(name) })),
    };
  } else {
    const key = primaryKeyOf(table);
    wanted = { table, values: key.map(({ name }) => ({ column: name, cell: valueOf(name) })) };
  }

  const quoted = (text: string) => quoteIdentifier(connection.dialect, text);
  const where = wanted.values.map(({ column, cell }) => {
    const type = wanted.table.columns.find(({ name }) => name === column)?.columnType;
    return `${quoted(column)} = ${spelled(type, textOf(cell) ?? "")}`;
  });
  const order = primaryKeyOf(wanted.table).map(({ name }) => quoted(name));
  const sorted =
    link?.side === "pointsHere" && order.length > 0 ? `\nORDER BY ${order.join(", ")}` : "";
  const sql = `SELECT *\nFROM ${quoted(wanted.table.name)}\nWHERE ${where.join(" AND ")}${sorted}`;
  state.statements.set(sql, wanted);

  const { maxRows } = defaults.limits.follow;
  const data = rowsWith(state, wanted);
  const rows = data.rows.slice(0, maxRows);
  const id = state.id("res");
  state.results.set(id, [rows]);
  state.found.set(id, { connection, table: wanted.table, columns: data.columns });
  return {
    resultId: id,
    table: { schema: wanted.table.schema, name: wanted.table.name },
    columns: data.columns,
    rows,
    more: data.rows.length > maxRows,
    sql,
  };
}
