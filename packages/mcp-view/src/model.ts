/**
 * What the server sends and how the view reads it.
 *
 * The answer to the agent's call carries a ticket in `_meta`. The view shows it to `read_view`,
 * whose answer carries one page in `_meta`. Neither is anywhere a model reads. Everything here is
 * checked before anything is drawn. Anything unexpected becomes a plain error state, never a
 * partial render.
 */

import type {
  Cell,
  ChartSpec,
  ChartType,
  ColumnType,
  Environment,
  Permission,
  QueryParam,
  ResultColumn,
  ResultEnvelope,
  ResultSchema,
  ViewPage,
  ViewTicket,
} from "@mirno/contracts";
import { CHART_NEEDS } from "@mirno/views/plain";

export const RESULT_SCHEMA: ResultSchema = "mirno.result/1";
export const TICKET_META_KEY = "mirno/ticket";
export const PAGE_META_KEY = "mirno/page";

/** A page once it is checked. */
export interface CheckedPage extends Omit<ViewPage, "result"> {
  result: Omit<ResultEnvelope, "schema" | "executedAt"> & {
    /** Missing only when the server sent something else. The view then leaves the line out. */
    executedAt: string | null;
  };
}

export type Failure =
  | { kind: "error"; message: string; code: string | null }
  | { kind: "unsupported"; message: string };

/** A `Record` over the generated type, so a new variant fails the type check until it is listed. */
const ENVIRONMENTS: Record<Environment, true> = {
  local: true,
  sandbox: true,
  productionDump: true,
  production: true,
  unclassified: true,
};
const PERMISSIONS: Record<Permission, true> = {
  readOnly: true,
  reviewChanges: true,
  restricted: true,
};
const COLUMN_TYPES: Record<ColumnType, true> = {
  bool: true,
  int: true,
  decimal: true,
  float: true,
  text: true,
  json: true,
  date: true,
  time: true,
  timestamp: true,
  uuid: true,
  bytes: true,
  unknown: true,
};
const CELL_TAGS: Record<Cell["t"], true> = {
  null: true,
  bool: true,
  int: true,
  decimal: true,
  float: true,
  text: true,
  json: true,
  date: true,
  time: true,
  timestamp: true,
  uuid: true,
  bytes: true,
  unsupported: true,
};

function isMember<T extends string>(set: Record<T, true>, value: string): value is T {
  return Object.hasOwn(set, value);
}

type Obj = Record<string, unknown>;

function isObject(value: unknown): value is Obj {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function str(value: unknown): string | null {
  return typeof value === "string" ? value : null;
}

export function isCell(value: unknown): value is Cell {
  if (!isObject(value)) return false;
  const tag = value["t"];
  if (typeof tag !== "string" || !isMember(CELL_TAGS, tag)) return false;
  switch (tag) {
    case "null":
      return true;
    case "bool":
      return typeof value["v"] === "boolean";
    case "bytes":
      return typeof value["size"] === "number";
    case "unsupported":
      return typeof value["type"] === "string";
    case "text":
      return (
        typeof value["v"] === "string" &&
        typeof value["bytes"] === "number" &&
        typeof value["truncated"] === "boolean"
      );
    case "timestamp":
      return typeof value["v"] === "string" && typeof value["zoned"] === "boolean";
    default:
      return typeof value["v"] === "string";
  }
}

function columnType(value: unknown): ColumnType | null {
  return typeof value === "string" && isMember(COLUMN_TYPES, value) ? value : null;
}

/** Every item read by `read`, or null when one of them is not what it should be. */
function listOf<T>(value: unknown, read: (item: Obj) => T | null): T[] | null {
  if (!Array.isArray(value)) return null;
  const items: T[] = [];
  for (const item of value) {
    const one = isObject(item) ? read(item) : null;
    if (one === null) return null;
    items.push(one);
  }
  return items;
}

function parseColumns(value: unknown): ResultColumn[] | null {
  const columns = listOf(value, (item): ResultColumn | null => {
    const id = str(item["id"]);
    const name = str(item["name"]);
    const type = columnType(item["type"]);
    if (id === null || name === null || type === null) return null;
    return { id, name, type, databaseType: str(item["databaseType"]) ?? "" };
  });
  const ids = new Set(columns?.map((column) => column.id));
  return columns?.length === ids.size ? columns : null;
}

function parseParams(value: unknown): QueryParam[] | null {
  return listOf(value, (item): QueryParam | null => {
    const label = str(item["label"]);
    const type = columnType(item["type"]);
    const cell = item["value"];
    if (label === null || type === null || (cell !== null && !isCell(cell))) return null;
    return { label, type, value: cell };
  });
}

function parseRows(value: unknown, width: number): Cell[][] | null {
  if (!Array.isArray(value)) return null;
  const rows: Cell[][] = [];
  for (const row of value) {
    if (!Array.isArray(row) || row.length !== width) return null;
    for (const cell of row) if (!isCell(cell)) return null;
    rows.push(row as Cell[]);
  }
  return rows;
}

/** Whether it can be drawn is decided with the rows, by the rules the app itself has. */
function parseChart(value: unknown): ChartSpec | null {
  if (!isObject(value)) return null;
  const chart = str(value["chart"]);
  const x = str(value["xColumnId"]);
  const y = str(value["yColumnId"]);
  const title = str(value["title"]);
  const measure = str(value["measure"]);
  const series = str(value["seriesColumnId"]);
  if (chart === null || !Object.hasOwn(CHART_NEEDS, chart)) return null;
  if (y === null || title === null || measure === null) return null;
  return {
    chart: chart as ChartType,
    yColumnId: y,
    title,
    measure,
    ...(x === null ? {} : { xColumnId: x }),
    ...(series === null ? {} : { seriesColumnId: series }),
  };
}

function errorText(result: Obj): { message: string; code: string | null } {
  const structured = result["structuredContent"];
  if (isObject(structured) && isObject(structured["error"])) {
    const message = str(structured["error"]["message"]);
    if (message !== null) return { message, code: str(structured["error"]["code"]) };
  }
  const content = result["content"];
  if (Array.isArray(content)) {
    for (const block of content) {
      if (isObject(block) && block["type"] === "text" && typeof block["text"] === "string") {
        return { message: block["text"], code: null };
      }
    }
  }
  return { message: "The tool reported an error.", code: null };
}

/** What went wrong in a tool call, or null when nothing did. */
export function failureOf(result: unknown): { message: string; code: string | null } | null {
  return isObject(result) && result["isError"] !== true
    ? null
    : errorText(isObject(result) ? result : {});
}

const UNREADABLE: Failure = { kind: "unsupported", message: "The result could not be read." };

/** The `_meta` of a `CallToolResult`, unless it is an error. */
function metaOf(result: unknown): { kind: "meta"; meta: Obj } | Failure {
  if (!isObject(result)) return UNREADABLE;
  if (result["isError"] === true) return { kind: "error", ...errorText(result) };
  const meta = result["_meta"];
  return { kind: "meta", meta: isObject(meta) ? meta : {} };
}

/** Reads the answer to the agent's call, as the host passed it on. */
export function parseAnswer(result: unknown): { kind: "ticket"; ticket: ViewTicket } | Failure {
  const read = metaOf(result);
  if (read.kind !== "meta") return read;
  const ticket = str(read.meta[TICKET_META_KEY]);
  if (ticket === null) {
    return { kind: "unsupported", message: "Open Mirno to see this result. It has no view here." };
  }
  return { kind: "ticket", ticket };
}

function count(value: unknown): number | null {
  return typeof value === "number" && Number.isInteger(value) && value >= 0 ? value : null;
}

function parseTarget(value: unknown): ResultEnvelope["target"] | null {
  if (!isObject(value)) return null;
  const name = str(value["name"]);
  const environment = str(value["environment"]);
  const permission = str(value["permission"]);
  if (name === null || environment === null || permission === null) return null;
  if (!isMember(ENVIRONMENTS, environment) || !isMember(PERMISSIONS, permission)) return null;
  return {
    name,
    project: str(value["project"]),
    environment,
    permission,
    snapshotAt: str(value["snapshotAt"]),
  };
}

/** Reads the answer to the view's own call. */
export function parsePage(result: unknown): { kind: "page"; page: CheckedPage } | Failure {
  const read = metaOf(result);
  if (read.kind !== "meta") return read;
  const page = read.meta[PAGE_META_KEY];
  const envelope = isObject(page) ? page["result"] : null;
  if (!isObject(page) || !isObject(envelope) || envelope["schema"] !== RESULT_SCHEMA) {
    return UNREADABLE;
  }
  const title = str(envelope["title"]);
  const sql = str(envelope["sql"]);
  const target = parseTarget(envelope["target"]);
  const columns = parseColumns(envelope["columns"]);
  const params = parseParams(envelope["params"]);
  const rowCount = count(envelope["rowCount"]);
  if (title === null || sql === null || target === null) return UNREADABLE;
  if (columns === null || params === null || rowCount === null) return UNREADABLE;
  const rows = parseRows(page["rows"], columns.length);
  const number = count(page["page"]);
  const pages = count(page["pages"]);
  if (rows === null || number === null || pages === null) return UNREADABLE;
  return {
    kind: "page",
    page: {
      result: {
        title,
        sample: envelope["sample"] === true,
        target,
        sql,
        params,
        note: str(envelope["note"]),
        executedAt: str(envelope["executedAt"]),
        columns,
        rowCount,
        truncated: envelope["truncated"] === true,
        chart: parseChart(envelope["chart"]),
        view: envelope["view"] === "chart" ? "chart" : "table",
      },
      artifactId: str(page["artifactId"]),
      page: number,
      pages,
      rows,
    },
  };
}
