import { defaults, type Dialect, type SetupLimits } from "@mirno/contracts";
import { parsePort, type FormValues } from "./form";
import {
  SECRET_KINDS,
  secretName,
  usesSecret,
  type EachSecret,
  type SecretInput,
} from "./secret-input";

/** The checks the window makes for early feedback. The service makes them again and decides. */

/**
 * Whether the form still shows the field a problem was filed under. A problem with a field that
 * is hidden, for example a key file after switching to the SSH agent, must not block anything.
 */
export function fieldInUse(values: FormValues, field: string): boolean {
  switch (field) {
    case "sqlitePath":
      return values.engine === "sqlite";
    case "host":
    case "port":
    case "database":
    case "user":
    case "changeUser":
    case "tls":
      return values.engine !== "sqlite";
    case "schema":
      return values.engine === "postgres";
    case "sshHost":
    case "sshPort":
    case "sshUser":
      return values.engine !== "sqlite" && values.ssh;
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

/** Control and invisible characters. `tests/shared/hidden-characters.json` ties this to the service. */
const HIDDEN = new RegExp(
  "[\\p{Cc}" +
    [
      "\\u00AD",
      "\\u034F",
      "\\u061C",
      "\\u115F-\\u1160",
      "\\u17B4-\\u17B5",
      "\\u180B-\\u180F",
      "\\u200B-\\u200F",
      "\\u2028-\\u202E",
      "\\u2060-\\u206F",
      "\\u2800",
      "\\u3164",
      "\\uFE00-\\uFE0F",
      "\\uFEFF",
      "\\uFFA0",
      "\\uFFF0-\\uFFFB",
      "\\u{1BCA0}-\\u{1BCA3}",
      "\\u{1D173}-\\u{1D17A}",
      "\\u{E0000}-\\u{E0FFF}",
    ].join("") +
    "]",
  "u",
);
const HOST_CHARACTERS = /^[A-Za-z0-9._:[\]-]+$/;
const ABSOLUTE_PATH = /^(\/|[A-Za-z]:[\\/]|\\\\)/;

const LOOPBACK_V4 = /^127(?:\.(?:0|[1-9]\d?|1\d\d|2[0-4]\d|25[0-5])){3}$/;

/** True for `localhost` and literal loopback addresses, as the service decides it. */
export function isLoopbackHost(host: string): boolean {
  const trimmed = host.trim();
  if (trimmed.toLowerCase() === "localhost") return true;
  const bare = trimmed.replace(/^\[/, "").replace(/\]$/, "");
  if (LOOPBACK_V4.test(bare)) return true;
  // One address has many spellings in IPv6. The parser writes them all alike.
  return /^[0-9a-f:]+$/i.test(bare) && URL.parse(`http://[${bare}]`)?.hostname === "[::1]";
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
    const changeUser = values.changeUser.trim();
    put(
      "changeUser",
      changeUser !== "" && changeUser === values.user.trim()
        ? "Use another account than the one that reads."
        : textProblem("the user name", values.changeUser, limits.userMaxChars, { required: false }),
    );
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
