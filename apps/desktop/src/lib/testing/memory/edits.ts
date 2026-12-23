import {
  defaults,
  type ArtifactVersion,
  type Cell,
  type CellEdit,
  type Connection,
  type ResultEditing,
} from "@mirno/contracts";
import { quoteIdentifier } from "@mirno/views/plain";
import { lumenTables } from "../lumen";
import { Failure } from "./failure";
import type { MemoryState } from "./state";

const invalid = (message: string) => new Failure({ code: "INVALID_REQUEST", message });

const expired = () =>
  new Failure({
    code: "RESULT_EXPIRED",
    message: "That result is no longer kept in memory. Run the query again to see it.",
    nextAction: "runAgain",
  });

interface Shown {
  version: ArtifactVersion;
  connection: Connection;
  pages: Cell[][][];
}

function shownBy(state: MemoryState, resultId: string): Shown {
  const pages = state.results.get(resultId);
  for (const artifact of state.artifacts.values()) {
    const version = artifact.versions.find((v) => v.result?.resultId === resultId);
    if (version && pages)
      return { version, pages, connection: state.connectionOf(artifact.target.connectionId) };
  }
  throw expired();
}

/** Knows a query of one table by its text. The real service takes the statement apart. */
function tableOf(sql: string): string | null {
  return /\bjoin\b/i.test(sql) ? null : (/\bfrom\s+(?:core\.)?(\w+)/i.exec(sql)?.[1] ?? null);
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
      return { columnId: shown.id, nullable: column?.nullable ?? false, readOnly: reason };
    }),
  };
}

const literal = (value: string | null): string =>
  value === null ? "NULL" : `'${value.replaceAll("'", "''")}'`;

/** One UPDATE for each edited row. The real service writes a single statement for all of them. */
export function changeOf(
  state: MemoryState,
  resultId: string,
  edits: readonly CellEdit[],
): { connection: Connection; title: string; intent: string; sql: string } {
  const editing = editingOf(state, resultId);
  if (editing.kind === "readOnly")
    throw new Failure({ code: "CAPABILITY_DISABLED", message: editing.reason });
  if (edits.length === 0) throw invalid("There is no edited cell to propose.");
  const { version, connection, pages } = shownBy(state, resultId);
  const rows = pages.flat();
  const columns = version.result?.columns ?? [];
  const byRow = new Map<number, CellEdit[]>();
  for (const edit of edits) byRow.set(edit.row, [...(byRow.get(edit.row) ?? []), edit]);
  const most = defaults.changes.rowsMax;
  if (byRow.size > most)
    throw invalid(`One change can have at most ${most} rows. Discard some of the edits.`);
  const quoted = (name: string) => quoteIdentifier(connection.dialect, name);
  const nameOf = (id: string) => columns.find((c) => c.id === id)?.name ?? id;
  const statements = [...byRow].map(([row, cells]) => {
    const stored = rows[row];
    if (!stored) throw expired();
    const set = cells.map((edit) => {
      const at = columns.findIndex((c) => c.id === edit.columnId);
      const rule = editing.columns[at];
      const type = columns[at]?.type;
      if (!rule) throw invalid("That column is not part of the result.");
      const wrong = (what: string) => invalid(`Row ${row + 1}, ${nameOf(edit.columnId)}: ${what}`);
      if (rule.readOnly !== null) throw wrong(rule.readOnly);
      if (edit.value === null && !rule.nullable) throw wrong("This column does not take NULL.");
      if (type === "int" && edit.value !== null && !/^\s*[-+]?\d+\s*$/.test(edit.value))
        throw wrong("Write a whole number.");
      return `${quoted(nameOf(edit.columnId))} = ${literal(edit.value)}`;
    });
    const where = columns.flatMap((column, at) => {
      const inKey = lumenTables()
        .find((t) => t.name === editing.table.name)
        ?.columns.some((c) => c.name === column.name && c.primaryKeyPosition !== null);
      const cell = stored[at];
      if (!inKey || !cell || !("v" in cell)) return [];
      const value = cell.t === "int" ? cell.v : literal(String(cell.v));
      return [`${quoted(column.name)} = ${value}`];
    });
    return `UPDATE ${quoted(editing.table.name)}\nSET ${set.join(",\n    ")}\nWHERE ${where.join(" AND ")}`;
  });
  const names = new Set(edits.map((edit) => nameOf(edit.columnId)));
  const what = names.size === 1 ? [...names][0] : `${names.size} columns`;
  const count = (many: number, one: string) => `${many} ${one}${many === 1 ? "" : "s"}`;
  return {
    connection,
    title: `Change ${what} in ${editing.table.name}`,
    intent: `Edited by hand in a result: ${count(edits.length, "cell")} in ${count(byRow.size, "row")}.`,
    sql: statements.join(";\n"),
  };
}
