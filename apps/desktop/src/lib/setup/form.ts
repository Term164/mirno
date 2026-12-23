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
  type SecretChange,
  type SecretState,
  type SecretStates,
  type SetupLimits,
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

function parsePort(text: string): number {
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

/* ---------- secrets ---------- */

export const SECRET_KINDS = ["password", "changePassword", "sshPassphrase"] as const;
export type SecretKind = (typeof SECRET_KINDS)[number];
/** One thing for each secret. */
export type EachSecret<T> = Record<SecretKind, T>;

export function eachSecret<T>(make: (kind: SecretKind) => T): EachSecret<T> {
  return {
    password: make("password"),
    changePassword: make("changePassword"),
    sshPassphrase: make("sshPassphrase"),
  };
}

const SECRET_NAMES: EachSecret<string> = {
  password: "password",
  changePassword: "password for changes",
  sshPassphrase: "key passphrase",
};

export function secretName(kind: SecretKind): string {
  return SECRET_NAMES[kind];
}

export interface SecretInput {
  change: "keep" | "clear" | "set";
  /** The typed text. It lives here and in the field that edits it, and nowhere else. */
  text: string;
}

export function noSecretInput(): SecretInput {
  return { change: "keep", text: "" };
}

/** True when the person has asked for something other than leaving the secret alone. */
export function secretTouched(input: SecretInput): boolean {
  return input.change === "clear" || (input.change === "set" && input.text !== "");
}

function secretChangeOf(input: SecretInput): SecretChange {
  if (input.change === "clear") return { kind: "clear" };
  if (input.change === "set" && input.text !== "") return { kind: "set", value: input.text };
  return { kind: "keep" };
}

/** What the form can still ask for. The rest is forgotten when the form is saved. */
export function usesPassword(values: FormValues): boolean {
  return values.engine !== "sqlite";
}

/** Only PostgreSQL connections change data through an account of its own so far. */
export function takesChangeAccount(values: FormValues): boolean {
  return values.engine === "postgres";
}

export function usesChangePassword(values: FormValues): boolean {
  return takesChangeAccount(values) && values.changeUser.trim() !== "";
}

export function usesPassphrase(values: FormValues): boolean {
  return values.engine !== "sqlite" && values.ssh && values.sshAuth === "keyFile";
}

export function usesSecret(values: FormValues, kind: SecretKind): boolean {
  switch (kind) {
    case "password":
      return usesPassword(values);
    case "changePassword":
      return usesChangePassword(values);
    case "sshPassphrase":
      return usesPassphrase(values);
  }
}

/**
 * The changes for a request. A secret the connection no longer takes is cleared when one is
 * held, so switching to SQLite or to the SSH agent does not leave an unused secret behind.
 */
export function secretChanges(
  values: FormValues,
  inputs: EachSecret<SecretInput>,
  states: SecretStates,
): EachSecret<SecretChange> {
  const leaving = (state: SecretState): SecretChange =>
    state === "notSet" ? { kind: "keep" } : { kind: "clear" };
  return eachSecret((kind) =>
    usesSecret(values, kind) ? secretChangeOf(inputs[kind]) : leaving(states[kind]),
  );
}

/**
 * Whether the form still shows the field a problem was filed under. A problem with a field that
 * is hidden, for example a key file after switching to the SSH agent, must not block anything.
 */
export function fieldInUse(values: FormValues, field: string): boolean {
  switch (field) {
    case "sqlitePath":
      return values.engine === "sqlite";
    case "caFile":
      return values.engine !== "sqlite" && values.tls === "verify";
    case "sshKeyPath":
      return values.engine !== "sqlite" && values.ssh && values.sshAuth === "keyFile";
    case "password":
    case "changePassword":
    case "sshPassphrase":
      return usesSecret(values, field);
    default:
      return true;
  }
}

/* ---------- checks the window makes for early feedback ---------- */

const HIDDEN =
  /[\p{Cc}\u061C\u200B-\u200F\u2028-\u202E\u2060-\u2069\uFEFF\uFFF9-\uFFFB\u{E0000}-\u{E007F}]/u;
const HOST_CHARACTERS = /^[A-Za-z0-9._:[\]-]+$/;
const ABSOLUTE_PATH = /^(\/|[A-Za-z]:[\\/]|\\\\)/;

export function isLoopbackHost(host: string): boolean {
  const trimmed = host.trim();
  if (trimmed.toLowerCase() === "localhost") return true;
  const bare = trimmed.replace(/^\[/, "").replace(/\]$/, "");
  if (/^127(\.\d{1,3}){3}$/.test(bare)) return bare.split(".").every((part) => Number(part) <= 255);
  return bare === "::1";
}

export type FieldErrors = Record<string, string>;

function textProblem(
  label: string,
  value: string,
  max: number,
  options: { required: boolean },
): string | null {
  const text = value.trim();
  if (text === "") return options.required ? `Enter ${label}.` : null;
  if ([...text].length > max) return `Use at most ${max} characters for ${label}.`;
  if (HIDDEN.test(text)) return `${capital(label)} has a hidden character. Remove it.`;
  return null;
}

function capital(text: string): string {
  return text.charAt(0).toUpperCase() + text.slice(1);
}

function pathProblem(label: string, value: string, max: number, required: boolean): string | null {
  const problem = textProblem(label, value, max, { required });
  if (problem) return problem;
  const text = value.trim();
  if (text !== "" && !ABSOLUTE_PATH.test(text)) {
    return `Use the full path of ${label}, starting at the root of a drive or folder tree.`;
  }
  return null;
}

function portProblem(label: string, value: string): string | null {
  const port = parsePort(value);
  return port >= 1 && port <= 65535 ? null : `Use a number from 1 to 65535 for ${label}.`;
}

function hostProblem(label: string, value: string, limits: SetupLimits): string | null {
  const problem = textProblem(label, value, limits.hostMaxChars, { required: true });
  if (problem) return problem;
  const host = value.trim();
  if (!HOST_CHARACTERS.test(host) || host.startsWith("-")) {
    return `${capital(label)} can hold letters, digits, dots, dashes and, for IPv6, colons.`;
  }
  return null;
}

function namespaceProblem(
  label: string,
  value: string,
  engine: Dialect,
  limits: SetupLimits,
  required: boolean,
): string | null {
  const problem = textProblem(label, value, limits.identifierMaxChars, { required });
  if (problem) return problem;
  const name = value.trim();
  if (name === "") return null;
  const lower = name.toLowerCase();
  const reserved =
    engine === "postgres" && lower.startsWith(defaults.setup.postgresReservedPrefix.toLowerCase());
  const system = defaults.setup.systemNames.some((entry) => entry.toLowerCase() === lower);
  if (reserved || system) {
    return `${name} is a system ${label.replace(/^the /, "")}. Choose the one that holds your data.`;
  }
  return null;
}

/** The rules the service will apply, run early so a mistake shows beside its field. */
export function validateValues(
  values: FormValues,
  limits: SetupLimits,
  options: { projectRequired: boolean },
): FieldErrors {
  const errors: FieldErrors = {};
  const put = (field: string, message: string | null) => {
    if (message) errors[field] = message;
  };
  if (options.projectRequired && values.projectId === null) {
    errors["project"] = "Choose a project, or create one.";
  }
  put("name", textProblem("a name", values.name, limits.nameMaxChars, { required: true }));

  if (values.engine === "sqlite") {
    put("sqlitePath", pathProblem("the file", values.sqlitePath, limits.pathMaxChars, true));
  } else {
    put("host", hostProblem("the host", values.host, limits));
    put("port", portProblem("the port", values.port));
    put("database", namespaceProblem("the database", values.database, values.engine, limits, true));
    if (values.engine === "postgres") {
      put("schema", namespaceProblem("the schema", values.schema, values.engine, limits, false));
    }
    put("user", textProblem("the user name", values.user, limits.userMaxChars, { required: true }));
    if (takesChangeAccount(values)) {
      const user = values.changeUser.trim();
      put(
        "changeUser",
        user !== "" && user === values.user.trim()
          ? "Use another account than the one that reads."
          : textProblem("the user name", values.changeUser, limits.userMaxChars, {
              required: false,
            }),
      );
    }
    if (values.tls === "verify") {
      put("caFile", pathProblem("the certificate file", values.caFile, limits.pathMaxChars, false));
    } else if (!isLoopbackHost(values.host)) {
      errors["tls"] =
        "This server is on another machine, so the connection must be encrypted. Choose verified TLS.";
    }
    if (values.ssh) {
      put("sshHost", hostProblem("the SSH host", values.sshHost, limits));
      put("sshPort", portProblem("the SSH port", values.sshPort));
      put(
        "sshUser",
        textProblem("the SSH user name", values.sshUser, limits.userMaxChars, { required: true }),
      );
      if (
        !errors["sshUser"] &&
        (/^-/.test(values.sshUser.trim()) || /\s/.test(values.sshUser.trim()))
      ) {
        errors["sshUser"] = "The SSH user name cannot start with a dash or contain spaces.";
      }
      if (values.sshAuth === "keyFile") {
        put(
          "sshKeyPath",
          pathProblem("the key file", values.sshKeyPath, limits.pathMaxChars, true),
        );
      }
    }
  }

  if (values.restricted.length > limits.restrictedColumnsMax) {
    errors["restricted"] = `Restrict at most ${limits.restrictedColumnsMax} columns.`;
  }
  for (const row of values.restricted) {
    const used = row.table.trim() !== "" || row.column.trim() !== "";
    if (!used) continue;
    put(
      `restricted.${row.key}.table`,
      textProblem("the table", row.table, limits.identifierMaxChars, { required: true }),
    );
    put(
      `restricted.${row.key}.column`,
      textProblem("the column", row.column, limits.identifierMaxChars, { required: true }),
    );
  }
  return errors;
}

/** Errors for a typed secret. The message never repeats the text. */
export function validateSecrets(
  values: FormValues,
  inputs: EachSecret<SecretInput>,
  limits: SetupLimits,
): FieldErrors {
  const errors: FieldErrors = {};
  for (const field of SECRET_KINDS) {
    const input = inputs[field];
    if (!usesSecret(values, field) || input.change !== "set") continue;
    const label = secretName(field);
    if (input.text === "") errors[field] = `Enter the ${label}, or choose another option.`;
    else if ([...input.text].length > limits.entryMaxChars)
      errors[field] = `The ${label} can have at most ${limits.entryMaxChars} characters.`;
    else if (input.text.includes("\0"))
      errors[field] = `The ${label} has a character that cannot be stored.`;
  }
  return errors;
}

export function isLowering(from: Environment, to: Environment): boolean {
  return isStrictEnvironment(from) && !isStrictEnvironment(to);
}
