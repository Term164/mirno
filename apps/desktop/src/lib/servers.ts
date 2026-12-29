import type { Connection } from "@mirno/contracts";

/** Connections as a list shows them: those picked from one server stand together under its name. */
export interface ConnectionGroup {
  id: string;
  /** The name of the server, or null for connections of their own. */
  server: string | null;
  connections: Connection[];
}

export function groupByServer(connections: readonly Connection[]): ConnectionGroup[] {
  const own: ConnectionGroup = { id: "", server: null, connections: [] };
  const servers = new Map<string, ConnectionGroup>();
  for (const connection of connections) {
    const { server } = connection;
    if (!server) {
      own.connections.push(connection);
      continue;
    }
    const group = servers.get(server.id);
    if (group) group.connections.push(connection);
    else servers.set(server.id, { id: server.id, server: server.name, connections: [connection] });
  }
  return [own, ...servers.values()].filter((group) => group.connections.length > 0);
}
