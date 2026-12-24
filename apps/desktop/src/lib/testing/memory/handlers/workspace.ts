import type { Connection } from "@mirno/contracts";
import { definitionOf, lumenCatalog } from "../../lumen";
import { Failure } from "../failure";
import type { Handlers } from "./types";

const FIXTURE_VERSION = "0.1.0-fixture";
const SERVER_VERSION = "SQLite 3.46";
/** The catalog was indexed this long ago. */
const INDEXED_AGO_MS = 120_000;

export const workspaceHandlers = {
  bootstrap: (service) => ({
    kind: "bootstrap",
    appVersion: FIXTURE_VERSION,
    contentStorage: service.contentStorage,
    projects: service.projects,
    connections: service.connections,
    providers: service.providers,
    accessRequests: service.access.ofPrograms,
  }),
  connect: (service, request) => {
    const current = service.connectionOf(request.connectionId);
    const next: Connection = {
      ...current,
      status: { kind: "connected", serverVersion: SERVER_VERSION },
    };
    service.connections = service.connections.map((c) => (c.id === current.id ? next : c));
    service.emit({ kind: "connection", connection: next });
    return { kind: "connect", connection: next };
  },
  disconnect: (service, request) => {
    const current = service.connectionOf(request.connectionId);
    const next: Connection = { ...current, status: { kind: "disconnected" } };
    service.connections = service.connections.map((c) => (c.id === current.id ? next : c));
    service.emit({ kind: "connection", connection: next });
    return { kind: "disconnect", connection: next };
  },
  setDefaultConnection: (service, request) => {
    const project = service.projects.find((p) => p.id === request.projectId);
    if (!project) throw new Failure({ code: "NOT_FOUND", message: "That project does not exist." });
    service.connectionOf(request.connectionId);
    const next = { ...project, defaultConnectionId: request.connectionId };
    service.projects = service.projects.map((p) => (p.id === project.id ? next : p));
    return { kind: "setDefaultConnection", project: next };
  },
  getCatalog: (service, request) => {
    const connection = service.connectionOf(request.connectionId);
    return {
      kind: "getCatalog",
      catalog: lumenCatalog(
        service.targetOf(connection),
        new Date(Date.now() - INDEXED_AGO_MS).toISOString(),
        connection.dialect,
      ),
    };
  },
  getDefinition: (service, request) => {
    service.connectionOf(request.connectionId);
    return {
      kind: "getDefinition",
      definition: { sql: definitionOf(request.object), truncated: false },
    };
  },
  listProviders: (service) => ({ kind: "listProviders", providers: service.providers }),
  openSetup: () => ({ kind: "openSetup" }),
} satisfies Partial<Handlers>;
