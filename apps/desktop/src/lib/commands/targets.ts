import { defaults } from "@mirno/contracts";
import type { AppState } from "../state/app.svelte";
import { previewQuery } from "../sql";

/** A place the palette can jump to. Unlike a command it has no shortcut. */
export interface Target {
  id: string;
  label: string;
  hint?: string;
  run: () => void | Promise<void>;
}

/** Schemas, connections, tables and threads of the project in front. */
export function paletteTargets(app: AppState): Target[] {
  const list: Target[] = [];
  const active = app.tabs.activeQuery;
  for (const connection of app.projectConnections) {
    list.push({
      id: `schema:${connection.id}`,
      label: `Open schema of ${connection.name}`,
      run: () => app.queries.openSchema(connection.id),
    });
    if (connection.userDefined) {
      list.push({
        id: `edit:${connection.id}`,
        label: `Edit connection ${connection.name}`,
        run: () => app.openSetup({ projectId: connection.projectId, connectionId: connection.id }),
      });
    }
    if (connection.id !== active?.connectionId) {
      list.push({
        id: `default:${connection.id}`,
        label: `New tabs start on ${connection.name}`,
        hint: "Open tabs stay put",
        run: () => app.setDefaultConnection(connection.id),
      });
    }
    const catalog = app.connections.catalogs.get(connection.id)?.catalog;
    for (const table of catalog?.tables ?? []) {
      list.push({
        id: `table:${connection.id}:${table.schema}.${table.name}`,
        label: `Query ${table.name} on ${connection.name}`,
        run: async () => {
          await app.queries.newQueryTab({
            connectionId: connection.id,
            sql: previewQuery(connection.dialect, table.schema, table.name),
            title: table.name,
          });
        },
      });
    }
  }
  for (const thread of app.threads.list.items.slice(0, defaults.palette.threadsListed)) {
    list.push({
      id: `thread:${thread.id}`,
      label: `Open thread: ${thread.title}`,
      run: () => app.threads.conversations.open(thread.id),
    });
  }
  return list;
}
