import { unknownKind, type Cell, type ColumnType, type QueryParam } from "@mirno/contracts";

export type ParseResult = { ok: true; cell: Cell } | { ok: false; message: string };

const INT = /^[+-]?\d+$/;
const DECIMAL = /^[+-]?(\d+\.?\d*|\.\d+)$/;
const FLOAT = /^[+-]?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?$|^[+-]?(Infinity|NaN)$/;
const DATE = /^\d{4}-\d{2}-\d{2}$/;
const TIME = /^\d{2}:\d{2}(:\d{2}(\.\d+)?)?$/;
const TIMESTAMP = /^\d{4}-\d{2}-\d{2}[ T]\d{2}:\d{2}(:\d{2}(\.\d+)?)?(Z|[+-]\d{2}:?\d{2})?$/;
const UUID = /^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$/;

/** Builds a typed value from what was typed. Numbers stay strings so no digit is lost. */
export function parseParamValue(type: ColumnType, input: string): ParseResult {
  const text = input;
  const trimmed = input.trim();
  switch (type) {
    case "text":
      return {
        ok: true,
        cell: {
          t: "text",
          v: text,
          truncated: false,
          bytes: new TextEncoder().encode(text).length,
        },
      };
    case "bool":
      if (/^(true|1)$/i.test(trimmed)) return { ok: true, cell: { t: "bool", v: true } };
      if (/^(false|0)$/i.test(trimmed)) return { ok: true, cell: { t: "bool", v: false } };
      return { ok: false, message: "Use true or false." };
    case "int":
      return INT.test(trimmed)
        ? { ok: true, cell: { t: "int", v: trimmed.replace(/^\+/, "") } }
        : { ok: false, message: "Use whole digits, such as 42." };
    case "decimal":
      return DECIMAL.test(trimmed)
        ? { ok: true, cell: { t: "decimal", v: trimmed.replace(/^\+/, "") } }
        : { ok: false, message: "Use digits with an optional decimal point." };
    case "float":
      return FLOAT.test(trimmed)
        ? { ok: true, cell: { t: "float", v: trimmed } }
        : { ok: false, message: "Use a number such as 1.5 or 2e-3." };
    case "json":
      try {
        JSON.parse(text);
        return { ok: true, cell: { t: "json", v: text } };
      } catch {
        return { ok: false, message: "This is not valid JSON." };
      }
    case "date":
      return DATE.test(trimmed)
        ? { ok: true, cell: { t: "date", v: trimmed } }
        : { ok: false, message: "Use YYYY-MM-DD." };
    case "time":
      return TIME.test(trimmed)
        ? { ok: true, cell: { t: "time", v: trimmed } }
        : { ok: false, message: "Use HH:MM or HH:MM:SS." };
    case "timestamp":
      return TIMESTAMP.test(trimmed)
        ? {
            ok: true,
            cell: { t: "timestamp", v: trimmed, zoned: /(Z|[+-]\d{2}:?\d{2})$/.test(trimmed) },
          }
        : {
            ok: false,
            message: "Use YYYY-MM-DD HH:MM:SS, with an offset such as Z if it has a time zone.",
          };
    case "uuid":
      return UUID.test(trimmed)
        ? { ok: true, cell: { t: "uuid", v: trimmed.toLowerCase() } }
        : { ok: false, message: "Use a UUID such as 123e4567-e89b-12d3-a456-426614174000." };
    case "bytes":
    case "unknown":
      return { ok: false, message: "This type cannot be typed in. Choose another type." };
    default:
      return unknownKind(
        type,
        { ok: false, message: "This type cannot be typed in. Choose another type." },
        "column type",
      );
  }
}

export function paramText(cell: Cell | null): string {
  if (!cell) return "";
  const kind = cell.t;
  switch (kind) {
    case "null":
      return "";
    case "bool":
      return cell.v ? "true" : "false";
    case "bytes":
    case "unsupported":
      return "";
    case "text":
    case "int":
    case "decimal":
    case "float":
    case "json":
    case "date":
    case "time":
    case "timestamp":
    case "uuid":
      return cell.v;
    default:
      return unknownKind(kind, "", "cell");
  }
}

/** Types a person can bind by typing. */
export const BINDABLE_TYPES: readonly ColumnType[] = [
  "text",
  "int",
  "decimal",
  "float",
  "bool",
  "date",
  "time",
  "timestamp",
  "uuid",
  "json",
];

/** Exactly `count` values, with empty ones added at the end where there are fewer. */
export function bindingsFor(values: readonly QueryParam[], count: number): QueryParam[] {
  const list = values.slice(0, count);
  while (list.length < count)
    list.push({ label: `Parameter ${list.length + 1}`, type: "text", value: null });
  return list;
}

export function isNullBinding(param: QueryParam): boolean {
  return param.value?.t === "null";
}

export function isMissing(param: QueryParam): boolean {
  return param.value === null;
}
