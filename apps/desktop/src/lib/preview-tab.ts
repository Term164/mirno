import type { CatalogTable, Connection } from "@mirno/contracts";
import type { AppState } from "./state/app.svelte";
import { previewQuery } from "./sql";

/** A new query tab that looks at the first rows of a table. */
export async function openPreview(
  app: AppState,
  connection: Pick<Connection, "id" | "dialect">,
  table: Pick<CatalogTable, "schema" | "name">,
): Promise<void> {
  await app.queries.newQueryTab({
    connectionId: connection.id,
    sql: previewQuery(connection.dialect, table.schema, table.name),
    title: table.name,
  });
}
