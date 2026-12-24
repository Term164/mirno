import type { Cell, ChartSpec, ChartType, ResultColumn } from "@mirno/contracts";
import { formatCount, isNumericType } from "../format/cell";
import { ColumnTypeScanner } from "../format/infer";
import { heatmap } from "./heatmap";
import { histogram } from "./histogram";
import { oneNumber } from "./number";
import { Refusal, typeWord, type ChartInput, type Place } from "./read";
import { scatter } from "./scatter";
import { compared, type SeriesModel } from "./series";

export type { ChartPoint, ChartSeries, SeriesModel } from "./series";

/** What every chart says besides its drawing. */
export interface ChartWords {
  title: string;
  measure: string;
  yName: string;
  summary: string;
  notes: string[];
  table: { headers: string[]; rows: string[][] };
}

export interface HistogramModel extends ChartWords {
  type: "histogram";
  /** From `from` up to, not including, `to`. */
  bins: { from: number; to: number; label: string; count: number }[];
}

export interface ScatterPoint {
  x: number;
  y: number;
  xLabel: string;
  yLabel: string;
}

export interface ScatterModel extends ChartWords {
  type: "scatter";
  xName: string;
  /** The horizontal positions are milliseconds in UTC. */
  overTime: boolean;
  groups: { name: string; points: ScatterPoint[] }[];
}

export interface HeatmapModel extends ChartWords {
  type: "heatmap";
  xName: string;
  columns: string[];
  rows: string[];
  cells: { column: number; row: number; value: number; label: string }[];
  low: number;
  high: number;
}

export interface NumberModel extends ChartWords {
  type: "number";
  value: string;
}

export type ChartModel = SeriesModel | HistogramModel | ScatterModel | HeatmapModel | NumberModel;

export type ChartBuild = { kind: "ok"; model: ChartModel } | { kind: "refused"; reason: string };

export interface ChartOptions {
  totalRows?: number | undefined;
  truncated?: boolean;
}

/** Which columns a kind of chart needs besides the measure. The service checks the same. */
export const CHART_NEEDS: Readonly<
  Record<ChartType, { x: boolean; series: "none" | "optional" | "required" }>
> = {
  line: { x: true, series: "optional" },
  area: { x: true, series: "optional" },
  bar: { x: true, series: "optional" },
  stacked: { x: true, series: "required" },
  share: { x: true, series: "required" },
  scatter: { x: true, series: "optional" },
  histogram: { x: false, series: "none" },
  heatmap: { x: true, series: "required" },
  number: { x: false, series: "none" },
};

const MISSING =
  "This chart refers to a column that is not in the result, so it cannot be drawn. Run the query again or pick other columns.";

function placed(columns: readonly ResultColumn[], id: string): Place {
  const at = columns.findIndex((column) => column.id === id);
  const column = columns[at];
  if (!column) throw new Refusal(MISSING);
  return { at, column };
}

function readInput(
  spec: ChartSpec,
  declared: readonly ResultColumn[],
  rows: readonly (readonly Cell[])[],
): ChartInput {
  const scanner = new ColumnTypeScanner(declared);
  scanner.update({ loadedCount: rows.length, rowAt: (i) => rows[i] });
  const columns = scanner.columns();
  const needs = CHART_NEEDS[spec.chart];
  const y = placed(columns, spec.yColumnId);
  const x = needs.x ? placed(columns, spec.xColumnId ?? "") : null;
  const wantsSeries =
    needs.series === "required" || (needs.series === "optional" && spec.seriesColumnId);
  const series = wantsSeries ? placed(columns, spec.seriesColumnId ?? "") : null;
  if (!isNumericType(y.column.type)) {
    throw new Refusal(
      `The column ${y.column.name} is ${typeWord(y.column.type)}, not a number, so it cannot be charted as a measure. Pick a numeric column.`,
    );
  }
  for (const label of [x, series]) {
    const type = label?.column.type;
    if (label && (type === "json" || type === "bytes" || type === "unknown")) {
      throw new Refusal(
        `The column ${label.column.name} is ${typeWord(type)} and cannot label a chart.`,
      );
    }
  }
  if (rows.length === 0) {
    throw new Refusal("There are no rows to chart. A result with no rows is a neutral result.");
  }
  return { spec, rows, x, y, series, notes: [] };
}

function read(input: ChartInput): ChartModel {
  const { chart } = input.spec;
  switch (chart) {
    case "line":
    case "area":
    case "bar":
    case "stacked":
    case "share":
      return compared(input, chart);
    case "scatter":
      return scatter(input);
    case "histogram":
      return histogram(input);
    case "heatmap":
      return heatmap(input);
    case "number":
      return oneNumber(input);
  }
}

export function buildChartModel(
  spec: ChartSpec,
  columns: readonly ResultColumn[],
  rows: readonly (readonly Cell[])[],
  options: ChartOptions = {},
): ChartBuild {
  try {
    const input = readInput(spec, columns, rows);
    if (options.totalRows !== undefined && options.totalRows > rows.length)
      input.notes.push(
        `Only the first ${formatCount(rows.length)} of ${formatCount(options.totalRows)} rows are drawn.`,
      );
    if (options.truncated)
      input.notes.push("The result was cut off at a limit, so the chart does not cover every row.");
    return { kind: "ok", model: read(input) };
  } catch (error) {
    if (error instanceof Refusal) return { kind: "refused", reason: error.message };
    throw error;
  }
}
