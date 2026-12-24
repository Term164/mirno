import type { CatalogTable, Connection } from "@mirno/contracts";
import type { AppState } from "./state/app.svelte";
import type { QueryTab } from "./state/tabs.svelte";
import { previewQuery } from "./sql";

/** Looks at a table whose tab is on its way. A double click asks for the same one twice. */
const opening = new Set<string>();

/**
 * Shows the first rows of a table, with the SQL on one line above them. The tab that already holds
 * this look at the table comes to the front. Otherwise a new one opens and runs, which is a read
 * like any other.
 */
export async function openPreview(
  app: AppState,
  connection: Pick<Connection, "id" | "dialect">,
  table: Pick<CatalogTable, "schema" | "name">,
): Promise<void> {
  const sql = previewQuery(connection.dialect, table.schema, table.name);
  const open = app.tabs
    .queryTabs()
    .find((tab) => tab.connectionId === connection.id && tab.sql === sql);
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
