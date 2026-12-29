import {
  DIALECTS,
  isStrictEnvironment,
  defaults,
  type AgentReads,
  type ConnectionDraft,
  type ConnectionId,
  type Dialect,
  type DraftEndpoint,
  type DraftServer,
  type Environment,
  type ProjectId,
  type RestrictedColumn,
  type SetupLimits,
} from "@mirno/contracts";

import { isLoopbackHost } from "./validate";

export type TlsChoice = "verify" | "loopbackOnly" | "unencrypted";
export type SshAuthChoice = "agent" | "keyFile";

/** What the person is editing. Everything is text, so a half-typed port is not an error yet. */
export interface FormValues {
  connectionId: ConnectionId | null;
  projectId: ProjectId | null;
  baseRevision: number | null;
  name: string;
  environment: Environment;
  engine: Dialect;
  sqlitePath: string;
  host: string;
  port: string;
  database: string;
  schema: string;
  user: string;
  /** The account that makes approved changes. Empty for a connection that only reads. */
  changeUser: string;
  tls: TlsChoice;
  caFile: string;
  ssh: boolean;
  sshHost: string;
  sshPort: string;
  sshUser: string;
  /** The pinned host key. Empty until the person accepts one a check returned. */
  sshHostKey: string;
  sshAuth: SshAuthChoice;
  sshKeyPath: string;
  agentReads: AgentReads;
  /** The columns agents never read. */
  restricted: RestrictedColumn[];
  /** A new copy under the same name takes the place of the database without a question. */
  followsReplaced: boolean;
}

export function engineLabel(engine: Dialect): string {
  switch (engine) {
    case "sqlite":
      return "SQLite";
    case "postgres":
      return "PostgreSQL";
    case "mysql":
      return "MySQL";
  }
}

/**
 * A name to start from: the file without its extension, or the database. Several databases, or one
 * that is not chosen yet, are named after their server.
 */
export function suggestedName(values: FormValues, limits: SetupLimits, several = false): string {
  const database = several ? "" : values.database.trim();
  const name =
    values.engine === "sqlite"
      ? (values.sqlitePath.trim().split(/[\\/]/).at(-1) ?? "").replace(/(?<=.)\.[^.]*$/, "")
      : database || values.host.trim();
  return [...name].slice(0, limits.nameMaxChars).join("").trim();
}

/** The port the engine listens on by default, from `config/defaults.json`. Empty for SQLite. */
export function defaultPort(engine: Dialect): string {
  if (engine === "sqlite") return "";
  return String(defaults.setup.defaultPorts[engine]);
}

function isDefaultPortOrEmpty(port: string): boolean {
  const trimmed = port.trim();
  return (
    trimmed === "" ||
    DIALECTS.some((engine) => engine !== "sqlite" && trimmed === defaultPort(engine))
  );
}

/** A new engine takes its own default port unless the person typed a port of their own. */
export function portAfterEngineChange(current: string, next: Dialect): string {
  return isDefaultPortOrEmpty(current) ? defaultPort(next) : current;
}

/** A form with nothing in it, for the moment before the service has answered. */
export function blankValues(): FormValues {
  return fromDraft({
    connectionId: null,
    projectId: null,
    baseRevision: null,
    name: "",
    environment: "unclassified",
    endpoint: {
      kind: "postgres",
      server: {
        host: "",
        port: Number(defaultPort("postgres")),
        database: "",
        schema: null,
        user: "",
        changeUser: null,
        tls: { kind: "verify", caFile: null },
        ssh: null,
      },
    },
    agentReads: "ask",
    restrictedColumns: [],
    followsReplaced: false,
  });
}

export function fromDraft(draft: ConnectionDraft): FormValues {
  const values: FormValues = {
    connectionId: draft.connectionId,
    projectId: draft.projectId,
    baseRevision: draft.baseRevision,
    name: draft.name,
    environment: draft.environment,
    engine: draft.endpoint.kind,
    sqlitePath: "",
    host: "",
    port: "",
    database: "",
    schema: "",
    user: "",
    changeUser: "",
    tls: "verify",
    caFile: "",
    ssh: false,
    sshHost: "",
    sshPort: "",
    sshUser: "",
    sshHostKey: "",
    sshAuth: "agent",
    sshKeyPath: "",
    agentReads: draft.agentReads,
    restricted: draft.restrictedColumns.map((column) => ({ ...column })),
    followsReplaced: draft.followsReplaced,
  };
  const endpoint = draft.endpoint;
  if (endpoint.kind === "sqlite") {
    values.sqlitePath = endpoint.path;
    return values;
  }
  const server = endpoint.server;
  values.host = server.host;
  values.port = String(server.port);
  values.database = server.database;
  values.schema = server.schema ?? "";
  values.user = server.user;
  values.changeUser = server.changeUser ?? "";
  values.tls = server.tls.kind;
  if (server.tls.kind === "verify") values.caFile = server.tls.caFile ?? "";
  if (server.ssh) {
    values.ssh = true;
    values.sshHost = server.ssh.host;
    values.sshPort = String(server.ssh.port);
    values.sshUser = server.ssh.user;
    values.sshHostKey = server.ssh.hostKey ?? "";
    if (server.ssh.auth.kind === "keyFile") {
      values.sshAuth = "keyFile";
      values.sshKeyPath = server.ssh.auth.path;
    }
  }
  return values;
}

export function parsePort(text: string): number {
  const trimmed = text.trim();
  return /^\d+$/.test(trimmed) ? Number(trimmed) : 0;
}

function serverOf(values: FormValues): DraftServer {
  const trimmed = (text: string) => text.trim();
  return {
    host: trimmed(values.host),
    port: parsePort(values.port),
    database: trimmed(values.database),
    schema:
      values.engine === "postgres" && trimmed(values.schema) !== "" ? trimmed(values.schema) : null,
    user: trimmed(values.user),
    changeUser: usesChangePassword(values) ? trimmed(values.changeUser) : null,
    tls:
      values.tls === "verify"
        ? { kind: "verify", caFile: trimmed(values.caFile) === "" ? null : trimmed(values.caFile) }
        : { kind: values.tls },
    ssh: values.ssh
      ? {
          host: trimmed(values.sshHost),
          port: parsePort(values.sshPort),
          user: trimmed(values.sshUser),
          hostKey: trimmed(values.sshHostKey) === "" ? null : trimmed(values.sshHostKey),
          auth:
            values.sshAuth === "keyFile"
              ? { kind: "keyFile", path: trimmed(values.sshKeyPath) }
              : { kind: "agent" },
        }
      : null,
  };
}

export function endpointOf(values: FormValues): DraftEndpoint {
  switch (values.engine) {
    case "sqlite":
      return { kind: "sqlite", path: values.sqlitePath.trim() };
    case "postgres":
      return { kind: "postgres", server: serverOf(values) };
    case "mysql":
      return { kind: "mysql", server: serverOf(values) };
  }
}

export function toDraft(values: FormValues): ConnectionDraft {
  return {
    connectionId: values.connectionId,
    projectId: values.projectId,
    baseRevision: values.baseRevision,
    name: values.name.trim(),
    environment: values.environment,
    endpoint: endpointOf(values),
    agentReads: values.agentReads,
    restrictedColumns: values.restricted.map(({ table, column }) => ({ table, column })),
    followsReplaced: values.followsReplaced && mayFollowReplaced(values),
  };
}

/* ---------- what a form can ask for ---------- */

/** What the form can still ask for. The rest is forgotten when the form is saved. */
export function usesPassword(values: FormValues): boolean {
  return values.engine !== "sqlite";
}

export function usesChangePassword(values: FormValues): boolean {
  return values.engine !== "sqlite" && values.changeUser.trim() !== "";
}

export function usesPassphrase(values: FormValues): boolean {
  return values.engine !== "sqlite" && values.ssh && values.sshAuth === "keyFile";
}

/** Whether new copies can take the place of the database. The service refuses it elsewhere. */
export function mayFollowReplaced(values: FormValues): boolean {
  return values.engine === "postgres" && !isStrictEnvironment(values.environment);
}

export function isLowering(from: Environment, to: Environment): boolean {
  return isStrictEnvironment(from) && !isStrictEnvironment(to);
}

/** Whether two names mean one column. The service compares them the same way. */
export function isSameColumn(a: RestrictedColumn, b: RestrictedColumn): boolean {
  return (
    a.table.toLowerCase() === b.table.toLowerCase() &&
    a.column.toLowerCase() === b.column.toLowerCase()
  );
}

/** Whether a list of hidden columns has this one. */
export function hides(hidden: readonly RestrictedColumn[], column: RestrictedColumn): boolean {
  return hidden.some((other) => isSameColumn(other, column));
}

/** Whether the database is on this computer. Behind a tunnel an address does not say so. */
export function isOnThisComputer(values: FormValues): boolean {
  return values.engine === "sqlite" || (!values.ssh && isLoopbackHost(values.host));
}

/** Where the form leads to: the server and the way there, without the account and the encryption. */
export function routeOf(values: FormValues): string {
  const name = (text: string) => text.trim().toLowerCase();
  // A half-typed port is not a number yet, and two of those are not the same.
  const port = (text: string) => parsePort(text) || text.trim();
  const ssh = values.ssh ? [name(values.sshHost), port(values.sshPort)] : [];
  return JSON.stringify([values.engine, name(values.host), port(values.port), ...ssh]);
}

/** The server and the login, without what belongs to one database of it. */
export function serverKeyOf(values: FormValues): string {
  return JSON.stringify(endpointOf({ ...values, database: "", schema: "", changeUser: "" }));
}

/** Whether the connection leads to another database, as the service decides it. */
function leadsElsewhere(before: FormValues, after: FormValues): boolean {
  const place = (values: FormValues) => {
    if (values.engine === "sqlite") return JSON.stringify(endpointOf(values));
    const { database, schema } = serverOf(values);
    return JSON.stringify([routeOf(values), database, schema ?? ""]);
  };
  return place(before) !== place(after);
}

/**
 * Whether a save lets agents read something without a question that they could not read so before.
 * The service decides it and asks the person outside the window. It asks nothing about a database
 * on this computer.
 */
export function opensReading(before: FormValues | null, after: FormValues): boolean {
  if (after.agentReads !== "withoutAsking" || isOnThisComputer(after)) return false;
  return (
    before?.agentReads !== "withoutAsking" ||
    leadsElsewhere(before, after) ||
    (before.tls !== "unencrypted" && after.tls === "unencrypted") ||
    (after.followsReplaced && !before.followsReplaced) ||
    before.restricted.some((column) => !hides(after.restricted, column))
  );
}
