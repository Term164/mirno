import type { CatalogTable, Connection } from "@mirno/contracts";
import { tableKey } from "./sql";
import type { AppState } from "./state/app.svelte";
import type { QueryTab } from "./state/tabs.svelte";
import { FIRST_LOOK, readLook, writeLook, type TableLook, type TableTab } from "./table-look";

/** Looks at a table whose tab is on its way. A double click asks for the same one twice. */
const opening = new Set<string>();

/**
 * The table a statement of this tab shows the rows of. Null for SQL that someone wrote, and until
 * the index of the connection is here.
 */
export function tableOfStatement(
  app: AppState,
  tab: QueryTab,
  statement: Pick<QueryTab, "sql" | "params">,
): TableTab | null {
  const catalog = app.connections.catalogs.get(tab.connectionId)?.catalog;
  const dialect = app.connection(tab.connectionId)?.dialect;
  return catalog && dialect ? readLook(dialect, catalog.tables, statement) : null;
}

/** Shows other rows of the table: another page, sorted, or only some. */
export async function lookAgain(
  app: AppState,
  tab: QueryTab,
  table: CatalogTable,
  look: TableLook,
): Promise<void> {
  const dialect = app.connection(tab.connectionId)?.dialect;
  if (dialect) await app.runner.replaceRows(tab, writeLook(dialect, table, look));
}

/**
 * Shows the first rows of a table, with the SQL on one line above them. The tab that already shows
 * rows of the table comes to the front. Otherwise a new one opens and runs, which is a read like
 * any other.
 */
export async function openPreview(
  app: AppState,
  connection: Pick<Connection, "id" | "dialect">,
  table: CatalogTable,
): Promise<void> {
  const { sql } = writeLook(connection.dialect, table, FIRST_LOOK);
  const open = app.tabs.queryTabs().find((tab) => {
    if (tab.connectionId !== connection.id) return false;
    const shown = tableOfStatement(app, tab, tab);
    return shown !== null && tableKey(shown.table) === tableKey(table);
  });
  if (open) app.tabs.activeId = open.id;
  const tab = open ?? (await newPreview(app, connection.id, sql, table.name));
  if (tab) tab.folded = true;
  if (tab && tab.versions.length === 0 && !tab.busy) await app.runner.run(tab);
}

/** `null` when it could not be opened, or when the same one is being opened already. */
async function newPreview(
  app: AppState,
  connectionId: string,
  sql: string,
  title: string,
): Promise<QueryTab | null> {
  const key = `${connectionId}\n${sql}`;
  if (opening.has(key)) return null;
  opening.add(key);
  try {
    return await app.queries.newQueryTab({ connectionId, sql, title, focus: false });
  } finally {
    opening.delete(key);
  }
}
