import {
  defaults,
  type ArtifactVersion,
  type CatalogColumn,
  type Cell,
  type CellEdit,
  type CatalogTable,
  type ColumnType,
  type Connection,
  type NewValue,
  type ResultEditing,
  type RowEditing,
} from "@mirno/contracts";
import { quoteIdentifier } from "@mirno/views/plain";
import { Failure } from "./failure";
import type { MemoryState } from "./state";

const invalid = (message: string) => new Failure({ code: "INVALID_REQUEST", message });

export const rowsGone = () =>
  new Failure({
    code: "RESULT_EXPIRED",
    message: "Those rows are no longer kept in memory. Run the query again to see them.",
    nextAction: "runAgain",
  });

const expired = () =>
  new Failure({
    code: "RESULT_EXPIRED",
    message: "That result is no longer kept in memory. Run the query again to see it.",
    nextAction: "runAgain",
  });

interface Shown {
  version: ArtifactVersion;
  connection: Connection;
  /** Of the tab that shows it. */
  title: string;
  pages: Cell[][][];
}

export function keptPages(state: MemoryState, resultId: string): Cell[][][] {
  const pages = state.results.get(resultId);
  if (!pages) throw expired();
  return pages;
}

export function shownBy(state: MemoryState, resultId: string): Shown {
  const pages = keptPages(state, resultId);
  for (const artifact of state.artifacts.values()) {
    const version = artifact.versions.find((v) => v.result?.resultId === resultId);
    if (version)
      return {
        version,
        pages,
        title: artifact.title,
        connection: state.connectionOf(artifact.target.connectionId),
      };
  }
  throw expired();
}

const choicesOf = (type: ColumnType, column: CatalogColumn | undefined): string[] =>
  type === "bool" ? ["true", "false"] : (column?.choices ?? []);

/** Knows a query of one table by its text. The real service takes the statement apart. */
export function tableOf(state: MemoryState, sql: string): CatalogTable | null {
  const name = nameIn(sql);
  return state.tables.find((table) => table.name === name) ?? null;
}

const nameIn = (sql: string): string | null =>
  /\bjoin\b/i.test(sql) ? null : (/\bfrom\s+(?:"?\w+"?\.)?"?(\w+)/i.exec(sql)?.[1] ?? null);

export const primaryKeyOf = (table: CatalogTable): CatalogColumn[] =>
  table.columns
    .filter((column) => column.primaryKeyPosition !== null)
    .sort((a, b) => (a.primaryKeyPosition ?? 0) - (b.primaryKeyPosition ?? 0));

/** Rows are added and deleted only on Local, and only in a table without a restricted column. */
function rowEditing(connection: Connection, table: CatalogTable): RowEditing {
  const refused = (reason: string): RowEditing => ({ kind: "refused", reason });
  if (connection.environment !== "local")
    return refused(
      "Mirno adds and deletes rows only on Local connections. Elsewhere it updates them. This change can be copied and run elsewhere.",
    );
  if (table.columns.some((column) => column.restricted))
    return refused(
      `${table.name} has a restricted column, so Mirno does not add or delete its rows.`,
    );
  return {
    kind: "allowed",
    columns: table.columns.map((column) => ({
      name: column.name,
      columnType: column.columnType,
      databaseType: column.databaseType,
      nullable: column.nullable && column.primaryKeyPosition === null,
      hasDefault: column.hasDefault,
      choices: choicesOf(column.columnType, column),
    })),
  };
}

export function editingOf(state: MemoryState, resultId: string): ResultEditing {
  const { version, connection } = shownBy(state, resultId);
  const readOnly = (reason: string): ResultEditing => ({ kind: "readOnly", reason });
  const { transactionalWrites } = connection.capabilities;
  if (transactionalWrites.kind === "disabled") return readOnly(transactionalWrites.reason);
  const name = nameIn(version.sql);
  if (name === null) return readOnly("These rows do not come from a table.");
  const table = tableOf(state, version.sql);
  if (!table) return readOnly("Mirno cannot tell which table row each of these rows is.");
  const columns = version.result?.columns ?? [];
  const key = primaryKeyOf(table);
  if (key.length === 0)
    return readOnly(`${name} has no primary key, so its rows cannot be told apart.`);
  const missing = key.filter((k) => !columns.some((c) => c.name === k.name));
  if (missing.length > 0) {
    const names = missing.map((k) => k.name).join(" and ");
    return readOnly(
      `Add ${names} to the query to edit its rows. The primary key of ${name} says which row is which.`,
    );
  }
  return {
    kind: "editable",
    table: { schema: table.schema, name },
    rows: rowEditing(connection, table),
    columns: columns.map((shown) => {
      const column = table.columns.find((c) => c.name === shown.name);
      let reason: string | null = null;
      if (!column) reason = "The query works this value out, so it is not a column of the table.";
      else if (column.primaryKeyPosition !== null)
        reason = "This is the key. It says which row this is, so it cannot be changed.";
      else if (column.restricted) reason = "This is a restricted column. Mirno does not change it.";
      return {
        columnId: shown.id,
        nullable: column?.nullable ?? false,
        readOnly: reason,
        choices: reason === null ? choicesOf(shown.type, column) : [],
      };
    }),
  };
}

const literal = (value: string): string => `'${value.replaceAll("'", "''")}'`;

const NOT_NULL = "This column does not take NULL.";

/** What stands for a value of this type in a statement. */
export function spelled(type: ColumnType | undefined, value: string): string {
  if (type === undefined || type === "text") return literal(value);
  const typed = value.trim();
  if (typed === "") throw new Error("Write a value, or set it to NULL.");
  if (type === "bool") {
    if (/^(true|t|1)$/i.test(typed)) return "TRUE";
    if (/^(false|f|0)$/i.test(typed)) return "FALSE";
    throw new Error("Write true or false.");
  }
  if (type === "bytes") throw new Error("Binary values cannot be edited here.");
  if (type !== "int") return literal(typed);
  if (!/^[-+]?\d+$/.test(typed)) throw new Error("Write a whole number.");
  return typed;
}

interface EditedRow {
  condition: string;
  key: string[];
  /** The new values by the place of their column in the result. */
  values: Map<number, string>;
}

/** The new value of one column in every edited row. A row that gets none keeps its own. */
function assignment(column: string, at: number, rows: readonly EditedRow[]): string {
  const [first, ...others] = rows.map((row) => row.values.get(at));
  if (first !== undefined && others.every((value) => value === first))
    return `${column} = ${first}`;
  const cases = rows
    .filter((row) => row.values.has(at))
    .map((row) => `\n      WHEN ${row.condition} THEN ${row.values.get(at)}`);
  return `${column} = CASE${cases.join("")}\n      ELSE ${column}\n    END`;
}

const count = (many: number, one: string) => `${many} ${one}${many === 1 ? "" : "s"}`;

interface Drafted {
  connection: Connection;
  title: string;
  intent: string;
  sql: string;
}

/** A result whose rows a change can be about, and what names one of them. */
function changeable(state: MemoryState, resultId: string) {
  const editing = editingOf(state, resultId);
  if (editing.kind === "readOnly")
    throw new Failure({ code: "CAPABILITY_DISABLED", message: editing.reason });
  const { version, connection, pages } = shownBy(state, resultId);
  const columns = version.result?.columns ?? [];
  const quoted = (text: string) => quoteIdentifier(connection.dialect, text);
  const table = state.tables.find((t) => t.name === editing.table.name);
  const key = (table ? primaryKeyOf(table) : []).map(({ name }) => ({
    name,
    at: columns.findIndex((shown) => shown.name === name),
  }));
  const stored = pages.flat();
  const keyOf = (index: number): string[] => {
    const cells = stored[index];
    if (!cells) throw rowsGone();
    return key.map(({ at }) => {
      const cell = cells[at];
      return spelled(columns[at]?.type, cell && "v" in cell ? String(cell.v) : "");
    });
  };
  const isRow = (own: readonly string[]) =>
    key.map(({ name }, k) => `${quoted(name)} = ${own[k]}`).join(" AND ");
  /** Exactly the rows with these keys. */
  const areRows = (keys: readonly string[][]): string => {
    const [only] = keys;
    if (keys.length === 1 && only) return isRow(only);
    const [column] = key;
    return key.length === 1 && column
      ? `${quoted(column.name)} IN (${keys.map(([value]) => value).join(", ")})`
      : keys.map((own) => `(${isRow(own)})`).join("\n   OR ");
  };
  return { editing, connection, columns, quoted, keyOf, isRow, areRows };
}

/** The new columns of a table whose rows can be added and deleted. */
function rowsOf({ editing }: ReturnType<typeof changeable>) {
  if (editing.rows.kind === "refused")
    throw new Failure({ code: "CAPABILITY_DISABLED", message: editing.rows.reason });
  return editing.rows.columns;
}

/** One new row, as the real service writes it. The parity check compares. */
export function newRowOf(
  state: MemoryState,
  resultId: string,
  values: readonly NewValue[],
): Drafted {
  const result = changeable(state, resultId);
  const known = rowsOf(result);
  const { editing, connection, quoted } = result;
  if (values.length === 0) throw invalid("Give at least one column a value.");
  const written = new Map<string, string>();
  for (const { column, value } of values) {
    const rule = known.find((one) => one.name === column);
    if (!rule) throw invalid("The table has no such column any more.");
    if (written.has(column)) throw invalid("A column can have only one value.");
    if (value === null && !rule.nullable) throw invalid(`${column}: ${NOT_NULL}`);
    try {
      written.set(column, value === null ? "NULL" : spelled(rule.columnType, value));
    } catch (error) {
      throw invalid(`${column}: ${(error as Error).message}`);
    }
  }
  const missing = known.filter(
    (rule) => !rule.nullable && !rule.hasDefault && !written.has(rule.name),
  );
  if (missing.length > 0) {
    const [needs, them] = missing.length === 1 ? ["needs", "it"] : ["need", "them"];
    const columns = missing.map((rule) => rule.name).join(", ");
    throw invalid(`${columns} ${needs} a value. The table has no default for ${them}.`);
  }
  const names = [...written.keys()].map(quoted).join(", ");
  return {
    connection,
    title: `Add a row to ${editing.table.name}`,
    intent: "Written by hand.",
    sql: `INSERT INTO ${quoted(editing.table.name)} (${names})\nVALUES (${[...written.values()].join(", ")})`,
  };
}

/** The deletion of rows of a result, as the real service writes it. The parity check compares. */
export function deletionOf(state: MemoryState, resultId: string, rows: readonly number[]): Drafted {
  const result = changeable(state, resultId);
  rowsOf(result);
  const { editing, connection, quoted, keyOf, areRows } = result;
  const chosen = [...new Set(rows)].sort((a, b) => a - b);
  if (chosen.length === 0) throw invalid("Select the rows to delete.");
  const most = defaults.changes.rowsMax;
  if (chosen.length > most)
    throw invalid(`One change can have at most ${most} rows. Select fewer.`);
  return {
    connection,
    title: `Delete ${count(chosen.length, "row")} from ${editing.table.name}`,
    intent: "Selected by hand in a result.",
    sql: `DELETE FROM ${quoted(editing.table.name)}\nWHERE ${areRows(chosen.map(keyOf))}`,
  };
}

/** One statement for all edited cells, as the real service writes it. The parity check compares. */
export function changeOf(
  state: MemoryState,
  resultId: string,
  edits: readonly CellEdit[],
): Drafted {
  const { editing, connection, columns, quoted, keyOf, isRow, areRows } = changeable(
    state,
    resultId,
  );
  const name = (at: number) => columns[at]?.name ?? "";

  const byRow = new Map<number, Map<number, string | null>>();
  for (const edit of edits) {
    const at = columns.findIndex((column) => column.id === edit.columnId);
    if (at < 0) throw invalid("That column is not part of the result.");
    const row = byRow.get(edit.row) ?? new Map<number, string | null>();
    if (row.has(at)) throw invalid("A cell can have only one new value.");
    byRow.set(edit.row, row.set(at, edit.value));
  }
  if (byRow.size === 0) throw invalid("There is no edited cell to propose.");
  const most = defaults.changes.rowsMax;
  if (byRow.size > most)
    throw invalid(`One change can have at most ${most} rows. Discard some of the edits.`);

  const inOrder = <T>(entries: Iterable<[number, T]>) => [...entries].sort(([a], [b]) => a - b);
  const rows = inOrder(byRow).map(([index, values]): EditedRow => {
    const own = keyOf(index);
    const next = inOrder(values).map(([at, value]): [number, string] => {
      const wrong = (what: string) => invalid(`Row ${index + 1}, ${name(at)}: ${what}`);
      const rule = editing.columns[at];
      if (rule?.readOnly) throw wrong(rule.readOnly);
      if (value === null) {
        if (!rule?.nullable) throw wrong(NOT_NULL);
        return [at, "NULL"];
      }
      try {
        return [at, spelled(columns[at]?.type, value)];
      } catch (error) {
        throw wrong((error as Error).message);
      }
    });
    return {
      condition: isRow(own),
      key: own,
      values: new Map(next),
    };
  });

  const edited = [...new Set(rows.flatMap((row) => [...row.values.keys()]))].sort((a, b) => a - b);
  const set = edited.map((at) => assignment(quoted(name(at)), at, rows));
  const what =
    edited.length === 1 ? `Change ${name(edited[0] ?? 0)}` : `Change ${edited.length} columns`;
  return {
    connection,
    title: `${what} in ${editing.table.name}`,
    intent: `Edited by hand in a result: ${count(edits.length, "cell")} in ${count(rows.length, "row")}.`,
    sql: `UPDATE ${quoted(editing.table.name)}\nSET ${set.join(",\n    ")}\nWHERE ${areRows(rows.map((row) => row.key))}`,
  };
}
