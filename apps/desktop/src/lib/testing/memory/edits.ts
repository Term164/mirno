import {
  defaults,
  type ArtifactVersion,
  type CatalogColumn,
  type Cell,
  type CellEdit,
  type ColumnType,
  type Connection,
  type ResultEditing,
} from "@mirno/contracts";
import { quoteIdentifier } from "@mirno/views/plain";
import { lumenTables } from "../lumen";
import { Failure } from "./failure";
import type { MemoryState } from "./state";

const invalid = (message: string) => new Failure({ code: "INVALID_REQUEST", message });

const rowsGone = () =>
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
function tableOf(sql: string): string | null {
  return /\bjoin\b/i.test(sql) ? null : (/\bfrom\s+(?:"?core"?\.)?"?(\w+)/i.exec(sql)?.[1] ?? null);
}

export function editingOf(state: MemoryState, resultId: string): ResultEditing {
  const { version, connection } = shownBy(state, resultId);
  const readOnly = (reason: string): ResultEditing => ({ kind: "readOnly", reason });
  const { transactionalWrites } = connection.capabilities;
  if (transactionalWrites.kind === "disabled") return readOnly(transactionalWrites.reason);
  const name = tableOf(version.sql);
  if (name === null) return readOnly("These rows do not come from a table.");
  const table = lumenTables().find((t) => t.name === name);
  if (!table) return readOnly("Mirno cannot tell which table row each of these rows is.");
  const columns = version.result?.columns ?? [];
  const key = table.columns.filter((c) => c.primaryKeyPosition !== null);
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

/** What stands for a value of this type in a statement. */
function spelled(type: ColumnType | undefined, value: string): string {
  if (type !== "int") return literal(value);
  if (!/^[-+]?\d+$/.test(value.trim())) throw new Error("Write a whole number.");
  return value.trim();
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

/** One statement for all edited cells, as the real service writes it. The parity check compares. */
export function changeOf(
  state: MemoryState,
  resultId: string,
  edits: readonly CellEdit[],
): { connection: Connection; title: string; intent: string; sql: string } {
  const editing = editingOf(state, resultId);
  if (editing.kind === "readOnly")
    throw new Failure({ code: "CAPABILITY_DISABLED", message: editing.reason });
  const { version, connection, pages } = shownBy(state, resultId);
  const columns = version.result?.columns ?? [];
  const name = (at: number) => columns[at]?.name ?? "";
  const quoted = (text: string) => quoteIdentifier(connection.dialect, text);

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

  const table = lumenTables().find((t) => t.name === editing.table.name);
  const key = (table?.columns ?? [])
    .filter((column) => column.primaryKeyPosition !== null)
    .map((column) => columns.findIndex((shown) => shown.name === column.name));
  const stored = pages.flat();
  const inOrder = <T>(entries: Iterable<[number, T]>) => [...entries].sort(([a], [b]) => a - b);
  const rows = inOrder(byRow).map(([index, values]): EditedRow => {
    const cells = stored[index];
    if (!cells) throw rowsGone();
    const own = key.map((at) => {
      const cell = cells[at];
      return spelled(columns[at]?.type, cell && "v" in cell ? String(cell.v) : "");
    });
    const next = inOrder(values).map(([at, value]): [number, string] => {
      const wrong = (what: string) => invalid(`Row ${index + 1}, ${name(at)}: ${what}`);
      const rule = editing.columns[at];
      if (rule?.readOnly) throw wrong(rule.readOnly);
      if (value === null) {
        if (!rule?.nullable) throw wrong("This column does not take NULL.");
        return [at, "NULL"];
      }
      try {
        return [at, spelled(columns[at]?.type, value)];
      } catch (error) {
        throw wrong((error as Error).message);
      }
    });
    return {
      condition: key.map((at, k) => `${quoted(name(at))} = ${own[k]}`).join(" AND "),
      key: own,
      values: new Map(next),
    };
  });

  const edited = [...new Set(rows.flatMap((row) => [...row.values.keys()]))].sort((a, b) => a - b);
  const [only] = rows;
  const condition =
    rows.length === 1
      ? only?.condition
      : key.length === 1
        ? `${quoted(name(key[0] ?? 0))} IN (${rows.map((row) => row.key[0]).join(", ")})`
        : rows.map((row) => `(${row.condition})`).join("\n   OR ");
  const set = edited.map((at) => assignment(quoted(name(at)), at, rows));
  const what =
    edited.length === 1 ? `Change ${name(edited[0] ?? 0)}` : `Change ${edited.length} columns`;
  const count = (many: number, one: string) => `${many} ${one}${many === 1 ? "" : "s"}`;
  return {
    connection,
    title: `${what} in ${editing.table.name}`,
    intent: `Edited by hand in a result: ${count(edits.length, "cell")} in ${count(rows.length, "row")}.`,
    sql: `UPDATE ${quoted(editing.table.name)}\nSET ${set.join(",\n    ")}\nWHERE ${condition}`,
  };
}
