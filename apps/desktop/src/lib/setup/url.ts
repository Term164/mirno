import type { Dialect } from "@mirno/contracts";
import { defaultPort, type FormValues } from "./form";
import { isLoopbackHost } from "./validate";

/** What a connection URL says. The password is kept apart, because it goes to its own field. */
export interface UrlParts {
  values: Partial<FormValues>;
  password: string | null;
}

export type ReadUrl =
  | { kind: "parts"; parts: UrlParts }
  /** It is meant as a connection URL. The text is not repeated, since it can hold a password. */
  | { kind: "unreadable"; message: string };

const ENGINES: Readonly<Record<string, Exclude<Dialect, "sqlite">>> = {
  postgres: "postgres",
  postgresql: "postgres",
  mysql: "mysql",
  mysql2: "mysql",
};

const SCHEME = /^(?:jdbc:)?([a-z][a-z0-9+.-]*):\/\//i;

const NOT_READ =
  "This connection URL could not be read. Fill in the fields, or write special characters in the password as %40 for @.";

const unreadable = (message: string): ReadUrl => ({ kind: "unreadable", message });

/** The schema in an `options` entry, which is how libpq passes settings to the server. */
function searchPath(options: string | null): string | null {
  const path = /(?:^|\s)-c\s*search_path=([^\s,]+)/.exec(options ?? "")?.[1];
  return path ?? null;
}

/**
 * Reads a connection URL as hosting services hand it out. Null for text that is no URL. Settings
 * that would weaken the encryption are left out: a server elsewhere stays verified, whatever the
 * URL asks for.
 */
export function readConnectionUrl(text: string): ReadUrl | null {
  const trimmed = text.trim().replace(/^(["'])(.*)\1$/, "$2");
  const scheme = SCHEME.exec(trimmed)?.[1]?.toLowerCase();
  if (!scheme) return null;
  const engine = Object.hasOwn(ENGINES, scheme) ? ENGINES[scheme] : undefined;
  if (!engine)
    return unreadable(
      "Mirno reads URLs that start with postgres:// or mysql://. Fill in the fields.",
    );
  const rest = trimmed.replace(SCHEME, "");
  // The parser ends the host at the first of these. With an `@` after it, a part of the password
  // would be read as the host or the database, where it can be seen. It takes `\` for a `/`.
  if (rest.includes("\\") || /[/?#]/.test(rest.slice(0, rest.lastIndexOf("@") + 1)))
    return unreadable(NOT_READ);
  // The parser skips slashes until it finds a host, and would take the database for one.
  if (/^(?:[/?#:]|$)/.test(rest.slice(rest.lastIndexOf("@") + 1)))
    return unreadable("This connection URL names no host. Fill in the fields.");
  let url: URL;
  let user: string;
  let password: string;
  let database: string;
  try {
    // The page's parser treats only the schemes of the web alike in every browser engine.
    url = new URL(`http://${rest}`);
    user = decodeURIComponent(url.username);
    password = decodeURIComponent(url.password);
    database = decodeURIComponent(url.pathname.replace(/^\//, ""));
  } catch {
    return unreadable(NOT_READ);
  }
  const { searchParams } = url;
  const host = decodeURIComponent(url.hostname).replace(/^\[(.*)\]$/, "$1");
  const schema =
    searchParams.get("schema") ??
    searchParams.get("currentSchema") ??
    searchPath(searchParams.get("options"));
  const caFile = searchParams.get("sslrootcert") ?? "";
  const plain = /^(disable|disabled|false)$/i.test(
    searchParams.get("sslmode") ?? searchParams.get("ssl-mode") ?? searchParams.get("ssl") ?? "",
  );
  // The parser leaves out the port the web uses by default, so it is read from the text.
  const port = url.port || (/^[^/?#]*:80(?:[/?#]|$)/.test(rest) ? "80" : "");
  return {
    kind: "parts",
    parts: {
      values: {
        engine,
        host,
        port: port || defaultPort(engine),
        database,
        schema: engine === "postgres" ? (schema ?? "") : "",
        user: user || (searchParams.get("user") ?? ""),
        tls: plain && isLoopbackHost(host) ? "loopbackOnly" : "verify",
        // `system` stands for the certificates of the computer, which are used anyway.
        caFile: caFile === "system" ? "" : caFile,
      },
      password: password || searchParams.get("password"),
    },
  };
}
