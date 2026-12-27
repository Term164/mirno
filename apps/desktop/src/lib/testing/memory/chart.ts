import type { Cell, ChartSpec, QueryParam, ResultColumn, TableRef } from "@mirno/contracts";
import { suggestChart } from "../../suggest";
import type { Dataset } from "../lumen";
import type { MemoryState } from "./state";

/** What the stand-in draws from an attached tab, or null when the tab has nothing to draw. */
export interface AttachedChart {
  title: string;
  sql: string;
  params: QueryParam[];
  /** What an agent needs access to for it. */
  tables: TableRef[];
  data: Dataset;
  chart: ChartSpec;
}

const tablesOf = (sql: string): TableRef[] =>
  [...sql.matchAll(/\b(?:from|join)\s+([\w."]+)/gi)].map(([, name = ""]) => {
    const parts = name.replaceAll('"', "").split(".");
    return { schema: parts.length > 1 ? parts[0]! : "core", name: parts.at(-1)! };
  });

const COUNTED: ResultColumn = {
  id: "rows",
  name: "rows",
  type: "int",
  databaseType: "INTEGER",
};

const isTime = (c: ResultColumn): boolean => c.type === "timestamp" || c.type === "date";

const keyOf = (cell: Cell): string =>
  cell.t === "timestamp" ? cell.v.slice(0, 10) : "v" in cell ? String(cell.v) : cell.t;

function countedBy(
  columns: readonly ResultColumn[],
  rows: readonly Cell[][],
  by: ResultColumn,
): Dataset {
  const at = columns.indexOf(by);
  const counts = new Map<string, number>();
  for (const row of rows) {
    const cell = row[at];
    if (!cell || cell.t === "null") continue;
    counts.set(keyOf(cell), (counts.get(keyOf(cell)) ?? 0) + 1);
  }
  const time = isTime(by);
  const sorted = [...counts].sort((a, b) => (time ? a[0].localeCompare(b[0]) : b[1] - a[1]));
  const label = (value: string): Cell =>
    time
      ? { t: "date", v: value }
      : { t: "text", v: value, truncated: false, bytes: new TextEncoder().encode(value).length };
  return {
    columns: [time ? { ...by, type: "date" } : { ...by, type: "text" }, COUNTED],
    rows: sorted.map(([value, count]) => [label(value), { t: "int", v: String(count) }]),
  };
}

/** The column the question names, or else a date, or else a text whose values come up again. */
function columnToCount(
  columns: readonly ResultColumn[],
  rows: readonly Cell[][],
  question: string,
): ResultColumn | null {
  const words = new Set(question.toLowerCase().split(/[^\p{L}\p{N}_]+/u));
  const texts = columns.filter((c) => c.type === "text" || c.type === "bool");
  const times = columns.filter(isTime);
  return (
    [...times, ...texts].find((c) => words.has(c.name.toLowerCase())) ??
    times[0] ??
    texts.find((c) => countedBy(columns, rows, c).rows.length * 2 <= rows.length) ??
    null
  );
}

/** Draws the numbers a tab holds, or else counts its rows by the column the question names. */
export function chartOf(
  state: MemoryState,
  artifactId: string,
  question: string,
): AttachedChart | null {
  const version = state.artifactOf(artifactId).versions.findLast((v) => v.result !== null);
  if (!version?.result) return null;
  const { columns, resultId } = version.result;
  const rows = (state.results.get(resultId) ?? []).flat();
  const own = suggestChart(columns, rows.length);
  if (own)
    return {
      title: own.title,
      sql: version.sql,
      params: version.params,
      tables: tablesOf(version.sql),
      data: { columns, rows },
      chart: own,
    };
  const by = columnToCount(columns, rows, question);
  if (!by) return null;
  const time = isTime(by);
  return {
    title: `Rows by ${by.name}`,
    sql: `SELECT ${by.name}, COUNT(*) AS rows\nFROM (\n${version.sql.trim().replace(/;$/, "")}\n) AS attached\nGROUP BY ${by.name}`,
    params: version.params,
    tables: tablesOf(version.sql),
    data: countedBy(columns, rows, by),
    chart: {
      chart: time ? "line" : "bar",
      xColumnId: by.id,
      yColumnId: COUNTED.id,
      title: `Rows by ${by.name}`,
      measure: "Number of rows",
    },
  };
}
