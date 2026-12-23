/** Display helpers. Every string that came from a database passes through `inert` first. */

import { unknownKind, type Cell, type ResultColumn } from "@mirno/contracts";

// Control characters and bidirectional overrides can hide or reorder text. Show them as escapes.
const UNSAFE = /[\u0000-\u0008\u000b-\u001f\u007f-\u009f\u200e\u200f\u202a-\u202e\u2066-\u2069]/gu;

/** Text from a database, safe to place in the page. Svelte escapes markup; this removes spoofing. */
export function inert(text: string): string {
  return text.replace(UNSAFE, (ch) => `\\u{${ch.codePointAt(0)?.toString(16) ?? "?"}}`);
}

export interface CellView {
  /** Text to show. Empty for NULL, which is drawn as a marker. */
  text: string;
  kind: "null" | "empty" | "value";
  /** Quantities align right. Identifiers and text align left. */
  numeric: boolean;
  truncated: boolean;
  /** Spoken form for markers. */
  label: string | null;
}

const NUMERIC_TAGS = new Set(["int", "decimal", "float"]);

function identifierLike(column: ResultColumn): boolean {
  const name = column.name.toLowerCase();
  return name === "id" || name.endsWith("_id") || name === "uuid" || column.type === "uuid";
}

export function describeCell(cell: Cell, column: ResultColumn): CellView {
  const numeric = NUMERIC_TAGS.has(cell.t) && !identifierLike(column);
  const kind = cell.t;
  switch (kind) {
    case "null":
      return { text: "", kind: "null", numeric: false, truncated: false, label: "NULL" };
    case "bool":
      return value(cell.v ? "true" : "false", false);
    case "bytes":
      return value(`${cell.size.toLocaleString("en-US")} bytes`, false);
    case "unsupported":
      return value(`unsupported ${inert(cell.type)}`, false);
    case "text":
      if (cell.v === "" && !cell.truncated) {
        return { text: "", kind: "empty", numeric: false, truncated: false, label: "empty text" };
      }
      return {
        text: inert(cell.v),
        kind: "value",
        numeric: false,
        truncated: cell.truncated,
        label: cell.truncated
          ? `truncated, ${cell.bytes.toLocaleString("en-US")} bytes in all`
          : null,
      };
    case "int":
    case "decimal":
    case "float":
    case "json":
    case "date":
    case "time":
    case "timestamp":
    case "uuid":
      return value(inert(cell.v), numeric);
    default:
      return unknownKind(kind, value("unknown value", false), "cell");
  }
}

function value(text: string, numeric: boolean): CellView {
  return { text, kind: "value", numeric, truncated: false, label: null };
}

/** Plain text for a value the statement ran with. */
export function cellText(cell: Cell): string {
  const kind = cell.t;
  switch (kind) {
    case "null":
      return "NULL";
    case "bool":
      return cell.v ? "true" : "false";
    case "bytes":
      return `${cell.size} bytes`;
    case "unsupported":
      return inert(cell.type);
    case "int":
    case "decimal":
    case "float":
    case "json":
    case "text":
    case "date":
    case "time":
    case "timestamp":
    case "uuid":
      return inert(cell.v);
    default:
      return unknownKind(kind, "unknown value", "cell");
  }
}

const COMPACT = new Intl.NumberFormat("en-US", {
  notation: "compact",
  maximumSignificantDigits: 3,
});

/** "1.5M", "\u22123". Short enough for an axis. */
export function axisNumber(value: number): string {
  return COMPACT.format(value).replace("-", "\u2212");
}

/** "26 Oct" from a date or timestamp text, in UTC. Other text is returned as it is. */
export function shortDate(text: string, locale: string | undefined): string {
  const match = /^(\d{4})-(\d{2})-(\d{2})/.exec(text);
  if (match === null) return text;
  const date = new Date(Date.UTC(Number(match[1]), Number(match[2]) - 1, Number(match[3])));
  if (Number.isNaN(date.getTime())) return text;
  return new Intl.DateTimeFormat(locale, {
    day: "numeric",
    month: "short",
    timeZone: "UTC",
  }).format(date);
}

export function executedText(iso: string, locale: string | undefined): string | null {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return null;
  const text = new Intl.DateTimeFormat(locale, {
    day: "numeric",
    month: "short",
    year: "numeric",
    hour: "2-digit",
    minute: "2-digit",
    timeZone: "UTC",
    hour12: false,
  }).format(date);
  return `${text} UTC`;
}
