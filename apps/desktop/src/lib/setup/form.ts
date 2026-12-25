import {
  DIALECTS,
  isStrictEnvironment,
  defaults,
  type ConnectionDraft,
  type ConnectionId,
  type Dialect,
  type DraftEndpoint,
  type DraftServer,
  type Environment,
  type ProjectId,
} from "@mirno/contracts";

export type TlsChoice = "verify" | "loopbackOnly";
export type SshAuthChoice = "agent" | "keyFile";

export interface RestrictedRow {
  /** Identity of the row in the form, so a row keeps its focus when another is removed. */
  key: number;
  table: string;
  column: string;
}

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
  restricted: RestrictedRow[];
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

let rowKey = 0;
export function newRestrictedRow(table = "", column = ""): RestrictedRow {
  rowKey += 1;
  return { key: rowKey, table, column };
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
    restrictedColumns: [],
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
    restricted: draft.restrictedColumns.map((c) => newRestrictedRow(c.table, c.column)),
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
  if (server.tls.kind === "verify") {
    values.tls = "verify";
    values.caFile = server.tls.caFile ?? "";
  } else {
    values.tls = "loopbackOnly";
  }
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
      values.tls === "loopbackOnly"
        ? { kind: "loopbackOnly" }
        : { kind: "verify", caFile: trimmed(values.caFile) === "" ? null : trimmed(values.caFile) },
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
    restrictedColumns: values.restricted
      .filter((row) => row.table.trim() !== "" || row.column.trim() !== "")
      .map((row) => ({ table: row.table.trim(), column: row.column.trim() })),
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

export function isLowering(from: Environment, to: Environment): boolean {
  return isStrictEnvironment(from) && !isStrictEnvironment(to);
}
