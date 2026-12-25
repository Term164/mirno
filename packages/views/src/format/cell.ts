import { unknownKind, type Cell, type ColumnType, type ResultColumn } from "@mirno/contracts";
import { inert } from "./inert";

export type CellKind =
  | "null"
  | "empty"
  | "text"
  | "number"
  | "bool"
  | "json"
  | "binary"
  | "temporal"
  | "uuid"
  | "unsupported";

export interface CellDisplay {
  /** Text drawn in the grid. Always inert text, never markup. */
  text: string;
  kind: CellKind;
  /** The stored value is a preview of something longer. */
  truncated: boolean;
  /** Explains the display to assistive technology and tooltips. */
  description: string | null;
}

const NEWLINES = /\r\n|\r|\n/g;

export function formatBytes(size: number): string {
  if (size < 1024) return `${size} B`;
  const units = ["KiB", "MiB", "GiB", "TiB"];
  let value = size / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = value >= 100 ? 0 : value >= 10 ? 1 : 2;
  return `${value.toFixed(digits)} ${units[unit]}`;
}

export function formatCount(value: number): string {
  return new Intl.NumberFormat("en-US").format(value);
}

/** "1 row", "1,200 rows" */
export const counted = (count: number, one: string, many: string): string =>
  `${formatCount(count)} ${count === 1 ? one : many}`;

export const pluralRows = (count: number): string => counted(count, "row", "rows");

const UNKNOWN_DISPLAY: CellDisplay = {
  text: "unknown value",
  kind: "unsupported",
  truncated: false,
  description: "This window does not know this type of value",
};

/**
 * Describes a cell for the grid. Numbers keep every digit the database sent. Text is escaped with
 * `inert` unless `escape` is false.
 */
export function displayCell(cell: Cell, options: { escape?: boolean } = {}): CellDisplay {
  // Ordering and filtering compare the exact value. Only drawn text is escaped.
  const safe = options.escape === false ? (text: string) => text : inert;
  const kind = cell.t;
  switch (kind) {
    case "null":
      return { text: "NULL", kind: "null", truncated: false, description: "NULL" };
    case "bool":
      return { text: cell.v ? "true" : "false", kind: "bool", truncated: false, description: null };
    case "int":
    case "decimal":
    case "float":
      return { text: cell.v, kind: "number", truncated: false, description: null };
    case "text":
      if (cell.v === "" && !cell.truncated) {
        return { text: '""', kind: "empty", truncated: false, description: "Empty string" };
      }
      return {
        text: safe(cell.v.replace(NEWLINES, " ↵ ")),
        kind: "text",
        truncated: cell.truncated,
        description: cell.truncated
          ? `Truncated. Showing the first part of ${formatBytes(cell.bytes)}.`
          : null,
      };
    case "json":
      return {
        text: safe(cell.v.replace(NEWLINES, " ")),
        kind: "json",
        truncated: false,
        description: "JSON",
      };
    case "date":
    case "time":
      return { text: cell.v, kind: "temporal", truncated: false, description: null };
    case "timestamp":
      return {
        text: cell.v,
        kind: "temporal",
        truncated: false,
        description: cell.zoned ? "Timestamp with time zone" : "Timestamp without time zone",
      };
    case "uuid":
      return { text: cell.v, kind: "uuid", truncated: false, description: null };
    case "bytes":
      return {
        text: `binary · ${formatBytes(cell.size)}`,
        kind: "binary",
        truncated: false,
        description: `Binary value, ${cell.size} bytes`,
      };
    case "unsupported":
      return {
        text: safe(`unsupported ${cell.type}`),
        kind: "unsupported",
        truncated: false,
        description: "The driver cannot show this type",
      };
    default:
      return unknownKind(kind, UNKNOWN_DISPLAY, "cell");
  }
}

const IDENTIFIER_NAME = /(^|[_\s-])(id|uuid|guid|key|code|ref|sku|slug)$/i;

/** Identifiers stay left-aligned even when numeric. Quantities right-align. */
export function isIdentifierColumn(column: ResultColumn, forced: readonly string[] = []): boolean {
  if (forced.includes(column.id)) return true;
  return IDENTIFIER_NAME.test(column.name) || /^(pk|id)\d*$/i.test(column.name);
}

/** Identifiers and values that read as code are set in the monospace face. */
export function isMonoColumn(column: ResultColumn): boolean {
  switch (column.type) {
    case "uuid":
    case "json":
    case "date":
    case "time":
    case "timestamp":
    case "bytes":
      return true;
    default:
      return isIdentifierColumn(column);
  }
}

export function isNumericType(type: ColumnType): boolean {
  return type === "int" || type === "decimal" || type === "float";
}

export type Alignment = "start" | "end";

export function alignmentFor(
  column: ResultColumn,
  forcedIdentifiers: readonly string[] = [],
): Alignment {
  if (!isNumericType(column.type)) return "start";
  return isIdentifierColumn(column, forcedIdentifiers) ? "start" : "end";
}

/** Text for copying. Exact values only: nothing is rounded, trimmed or reformatted. */
export function copyText(cell: Cell): { text: string; incomplete: boolean } {
  const kind = cell.t;
  switch (kind) {
    case "null":
      return { text: "", incomplete: false };
    case "bool":
      return { text: cell.v ? "true" : "false", incomplete: false };
    case "int":
    case "decimal":
    case "float":
    case "json":
    case "date":
    case "time":
    case "timestamp":
    case "uuid":
      return { text: cell.v, incomplete: false };
    case "text":
      return { text: cell.v, incomplete: cell.truncated };
    case "bytes":
      return { text: `[binary ${cell.size} bytes]`, incomplete: true };
    case "unsupported":
      return { text: `[unsupported ${cell.type}]`, incomplete: true };
    default:
      return unknownKind(kind, { text: "[unknown value]", incomplete: true }, "cell");
  }
}

/**
 * A spreadsheet reads text that starts with one of these as a formula. Some skip blank, control and
 * invisible characters first, and some accept the full-width forms, so both count. The service has
 * the same rule for the files it writes, and `tests/shared/skipped-characters.json` ties the two.
 */
const FORMULA_START =
  /^(?:[\t\r\n]|[\s\p{Cc}\p{DI}\u2800\ufff9-\ufffb]*[=+\-@\uff1d\uff0b\uff0d\uff20])/u;

export function startsLikeFormula(text: string): boolean {
  return FORMULA_START.test(text);
}

function quoteTsv(text: string): string {
  return /[\t\r\n"]/.test(text) ? `"${text.replace(/"/g, '""')}"` : text;
}

/**
 * One TSV field. A tab, line break or quote forces quoting, and an empty string is written as
 * two quotes so it can be told apart from NULL, which stays blank.
 *
 * `risky` is set for text and JSON that a spreadsheet would run as a formula. With
 * `spreadsheet`, those fields get an apostrophe in front. Typed numbers are never touched.
 */
export function tsvField(
  cell: Cell,
  options: { spreadsheet?: boolean } = {},
): { text: string; incomplete: boolean; risky: boolean } {
  const { text, incomplete } = copyText(cell);
  if (cell.t === "text" && text === "") return { text: '""', incomplete, risky: false };
  const risky = (cell.t === "text" || cell.t === "json") && startsLikeFormula(text);
  return { text: quoteTsv(risky && options.spreadsheet ? `'${text}` : text), incomplete, risky };
}

export function tsvHeader(
  name: string,
  options: { spreadsheet?: boolean } = {},
): { text: string; risky: boolean } {
  const risky = startsLikeFormula(name);
  return { text: quoteTsv(risky && options.spreadsheet ? `'${name}` : name), risky };
}

/** A true minus sign and an explicit plus, for changes and negative values. */
export function signedNumber(value: string, options: { plus?: boolean } = {}): string {
  const text = value.trim();
  if (text.startsWith("-")) return `−${text.slice(1)}`;
  if (text.startsWith("+")) return options.plus ? text : text.slice(1);
  if (options.plus && !/^0+(\.0+)?$/.test(text)) return `+${text}`;
  return text;
}
