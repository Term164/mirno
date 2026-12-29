import type { Connection } from "@mirno/contracts";

/** Connections as a list shows them: those picked from one server stand together under its name. */
export interface ConnectionGroup {
  id: string;
  /** The name of the server, or null for connections of their own. */
  server: string | null;
  /** How many databases appeared on the server since the list was last looked at. */
  news: number;
  connections: Connection[];
}

export function groupByServer(connections: readonly Connection[]): ConnectionGroup[] {
  const own: ConnectionGroup = { id: "", server: null, news: 0, connections: [] };
  const servers = new Map<string, ConnectionGroup>();
  for (const connection of connections) {
    const { server } = connection;
    if (!server) {
      own.connections.push(connection);
      continue;
    }
    const group = servers.get(server.id);
    const news = connection.newOnServer ?? 0;
    if (group) {
      group.connections.push(connection);
      // Databases with a login of their own can see fewer.
      group.news = Math.max(group.news, news);
    } else {
      const { id, name } = server;
      servers.set(id, { id, server: name, news, connections: [connection] });
    }
  }
  return [own, ...servers.values()].filter((group) => group.connections.length > 0);
}
