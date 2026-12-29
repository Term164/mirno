import type { Connection } from "@mirno/contracts";
import { environmentLabel } from "@mirno/views";

/** Connections as a list shows them: those picked from one server stand together under its name. */
export interface ConnectionGroup {
  id: string;
  /** The name of the server, or null for connections of their own. */
  server: string | null;
  /** How many databases appeared on the server since the list was last looked at. */
  news: number;
  /** One of them, when what can be done with each and what it is are the same for all of them. */
  label: Connection | null;
  connections: Connection[];
}

const sameLabel = (one: Connection, other: Connection) =>
  one.environment === other.environment &&
  one.permission === other.permission &&
  (one.snapshotAt ?? null) === (other.snapshotAt ?? null);

/** Those with each word in their name, the name of their server or their environment. */
export function findConnections(connections: readonly Connection[], text: string): Connection[] {
  const words = text.toLowerCase().split(/\s+/).filter(Boolean);
  return connections.filter((connection) => {
    const { name, server, environment } = connection;
    const about = [name, server?.name ?? "", environmentLabel(environment)].join(" ").toLowerCase();
    return words.every((word) => about.includes(word));
  });
}

export function groupByServer(connections: readonly Connection[]): ConnectionGroup[] {
  const own: ConnectionGroup = { id: "", server: null, news: 0, label: null, connections: [] };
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
      servers.set(id, { id, server: name, news, label: null, connections: [connection] });
    }
  }
  for (const group of servers.values()) {
    const [first] = group.connections;
    if (first && group.connections.every((one) => sameLabel(first, one))) group.label = first;
  }
  return [own, ...servers.values()].filter((group) => group.connections.length > 0);
}
