import type { CatalogTable, Connection } from "@mirno/contracts";
import type { AppState } from "./state/app.svelte";
import { previewQuery } from "./sql";

/**
 * Shows the first rows of a table. The tab that already holds this look at the table comes to the
 * front. Otherwise a new one opens and runs, which is a read like any other.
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
  const tab =
    open ??
    (await app.queries.newQueryTab({
      connectionId: connection.id,
      sql,
      title: table.name,
      focus: false,
    }));
  if (tab && tab.versions.length === 0 && !tab.busy) await app.runner.run(tab);
}
