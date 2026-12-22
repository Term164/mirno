/**
 * What the server sends and how the view reads it.
 *
 * `structuredContent` carries the display envelope: target, title, SQL, columns and chart.
 * Rows travel in `_meta["mirno/rows"]`, which the MCP Apps spec keeps out of model context.
 * Everything here is validated before anything is drawn. Anything unexpected becomes a
 * plain error state, never a partial render.
 */

import type { Cell, ChartSpec, ColumnType, Environment, Permission } from "@mirno/contracts";

export const RESULT_SCHEMA = "mirno.result/1";
export const ROWS_META_KEY = "mirno/rows";

export interface ViewColumn {
  id: string;
  name: string;
  type: ColumnType;
}

export interface ViewTarget {
  name: string;
  project: string | null;
  environment: Environment;
  permission: Permission;
  /** Replaces the permission text, for example "18 Dec snapshot". */
  detail: string | null;
}

export interface ViewParam {
  label: string;
  value: string;
}

export interface ViewResult {
  title: string;
  sample: boolean;
  target: ViewTarget;
  sql: string;
  params: ViewParam[];
  note: string | null;
  executedAt: string | null;
  columns: ViewColumn[];
  rows: Cell[][];
  /** Rows the whole result holds. May exceed `rows.length`. */
  rowCount: number;
  truncated: boolean;
  chart: ChartSpec | null;
  preferred: "table" | "chart";
}

export type Parsed =
  | { kind: "result"; result: ViewResult }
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
const NUMERIC_COLUMN_TYPES: readonly ColumnType[] = ["int", "decimal", "float"];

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

function parseColumns(value: unknown): ViewColumn[] | null {
  if (!Array.isArray(value)) return null;
  const columns: ViewColumn[] = [];
  const seen = new Set<string>();
  for (const item of value) {
    if (!isObject(item)) return null;
    const id = str(item["id"]);
    const name = str(item["name"]);
    const type = str(item["type"]);
    if (id === null || name === null || type === null) return null;
    if (!isMember(COLUMN_TYPES, type) || seen.has(id)) return null;
    seen.add(id);
    columns.push({ id, name, type });
  }
  return columns;
}

function parseParams(value: unknown): ViewParam[] | null {
  if (value === undefined || value === null) return [];
  if (!Array.isArray(value)) return null;
  const params: ViewParam[] = [];
  for (const item of value) {
    if (!isObject(item)) return null;
    const label = str(item["label"]);
    const text = str(item["value"]);
    if (label === null || text === null) return null;
    params.push({ label, value: text });
  }
  return params;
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

/** A chart is drawn only when its columns exist and have usable types. Otherwise the table stands alone. */
function parseChart(value: unknown, columns: ViewColumn[]): ChartSpec | null {
  if (!isObject(value)) return null;
  const chart = str(value["chart"]);
  const x = str(value["xColumnId"]);
  const y = str(value["yColumnId"]);
  const title = str(value["title"]);
  const measure = str(value["measure"]);
  const series = value["seriesColumnId"];
  if (chart !== "bar" && chart !== "line") return null;
  if (x === null || y === null || title === null || measure === null) return null;
  const byId = new Map(columns.map((c) => [c.id, c]));
  const yColumn = byId.get(y);
  if (!byId.has(x) || yColumn === undefined) return null;
  if (!NUMERIC_COLUMN_TYPES.includes(yColumn.type)) return null;
  if (series !== undefined && (typeof series !== "string" || !byId.has(series))) return null;
  const spec: ChartSpec = { chart, xColumnId: x, yColumnId: y, title, measure };
  if (typeof series === "string") spec.seriesColumnId = series;
  return spec;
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

/** Reads a `CallToolResult` as the host delivered it. */
export function parseToolResult(result: unknown): Parsed {
  if (!isObject(result)) return { kind: "unsupported", message: "The result was not readable." };
  if (result["isError"] === true) return { kind: "error", ...errorText(result) };

  const structured = result["structuredContent"];
  if (!isObject(structured) || structured["schema"] !== RESULT_SCHEMA) {
    return { kind: "unsupported", message: "This result has no view in Mirno." };
  }
  const unreadable: Parsed = { kind: "unsupported", message: "The result could not be read." };

  const title = str(structured["title"]);
  const sql = str(structured["sql"]);
  const target = structured["target"];
  const columns = parseColumns(structured["columns"]);
  const params = parseParams(structured["params"]);
  if (title === null || sql === null || !isObject(target) || columns === null || params === null) {
    return unreadable;
  }

  const name = str(target["name"]);
  const environment = str(target["environment"]);
  const permission = str(target["permission"]);
  if (name === null || environment === null || permission === null) return unreadable;
  if (!isMember(ENVIRONMENTS, environment) || !isMember(PERMISSIONS, permission)) {
    return unreadable;
  }

  const meta = result["_meta"];
  const rows = parseRows(isObject(meta) ? meta[ROWS_META_KEY] : undefined, columns.length);
  if (rows === null) return unreadable;

  const rowCount = structured["rowCount"];
  const view = str(structured["view"]);
  const chart = parseChart(structured["chart"], columns);
  return {
    kind: "result",
    result: {
      title,
      sample: structured["sample"] === true,
      target: {
        name,
        project: str(target["project"]),
        environment,
        permission,
        detail: str(target["detail"]),
      },
      sql,
      params,
      note: str(structured["note"]),
      executedAt: str(structured["executedAt"]),
      columns,
      rows,
      rowCount:
        typeof rowCount === "number" && Number.isInteger(rowCount) && rowCount >= rows.length
          ? rowCount
          : rows.length,
      truncated: structured["truncated"] === true,
      chart,
      preferred: view === "chart" && chart !== null ? "chart" : "table",
    },
  };
}
