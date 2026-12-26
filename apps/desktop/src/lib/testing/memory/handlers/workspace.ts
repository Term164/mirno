import type { Connection } from "@mirno/contracts";
import { providerStatusText } from "../../../rules/provider";
import { allCapabilities, definitionOf, lumenCatalog, noCapabilitiesYet } from "../../lumen";
import { Failure } from "../failure";
import { FIXTURE_VERSION, type MemoryState } from "../state";
import type { Handlers } from "./types";

const SERVER_VERSION = "SQLite 3.46";
/** The catalog was indexed this long ago. */
const INDEXED_AGO_MS = 120_000;

function needPublicPages(service: MemoryState): void {
  if (!service.publicPages)
    throw new Failure({
      code: "CAPABILITY_DISABLED",
      message: "Mirno has no public releases yet. This works from the first one on.",
    });
}

export const workspaceHandlers = {
  bootstrap: (service) => ({
    kind: "bootstrap",
    appVersion: FIXTURE_VERSION,
    publicPages: service.publicPages,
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
      capabilities:
        current.capabilities === noCapabilitiesYet ? allCapabilities : current.capabilities,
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
    const catalog = lumenCatalog(
      service.targetOf(connection),
      new Date(Date.now() - INDEXED_AGO_MS).toISOString(),
      connection.dialect,
    );
    return {
      kind: "getCatalog",
      catalog: service.tables ? { ...catalog, tables: service.tables } : catalog,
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
  addSample: (service) => ({ kind: "addSample", connection: service.sampleConnection() }),
  checkForUpdate: (service) => {
    needPublicPages(service);
    const version = service.newestRelease;
    return {
      kind: "checkForUpdate",
      update:
        version === null || version === FIXTURE_VERSION
          ? { kind: "newest" }
          : { kind: "available", version },
    };
  },
  getProblemReport: (service) => ({
    kind: "getProblemReport",
    report: [
      `Mirno ${FIXTURE_VERSION}`,
      "System: Sample system",
      ...service.providers.map((p) => `${p.name}: ${providerStatusText(p.status)}`),
      "",
      "This build keeps no log.",
      "",
    ].join("\n"),
  }),
  openHelp: (service, { place }) => {
    if (place !== "logFile") needPublicPages(service);
    service.opened.push(place);
    return { kind: "openHelp" };
  },
} satisfies Partial<Handlers>;
