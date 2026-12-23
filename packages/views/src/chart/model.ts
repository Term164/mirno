import type { Cell, ChartSpec, ColumnType, ResultColumn } from "@mirno/contracts";
import { displayCell, formatCount, isNumericType, signedNumber } from "../format/cell";
import { ColumnTypeScanner } from "../format/infer";
import { compareCells } from "../grid/model";

/** Bars are told apart by colour and pattern, so three. Lines add markers, dashes and end labels. */
export const MAX_SERIES = 3;
export const MAX_LINE_SERIES = 6;
export const DEFAULT_MAX_CATEGORIES = 30;

export interface ChartPoint {
  /** Category text, or the x value of a line. */
  x: string;
  /** Plotted value. Double precision, so only for positions. */
  value: number;
  /** Exact value with a true minus sign, for labels and the table. */
  label: string;
}

export interface ChartSeries {
  name: string;
  points: ChartPoint[];
}

export interface ChartModel {
  type: "bar" | "line";
  title: string;
  measure: string;
  xName: string;
  yName: string;
  /** Categories in drawing order. For lines, the x values in time order. */
  categories: string[];
  series: ChartSeries[];
  hasNegative: boolean;
  summary: string;
  notes: string[];
  table: { headers: string[]; rows: string[][] };
}

export type ChartBuild = { kind: "ok"; model: ChartModel } | { kind: "refused"; reason: string };

const refuse = (reason: string): ChartBuild => ({ kind: "refused", reason });

function typeWord(type: ColumnType): string {
  return type === "unknown" ? "of an unknown type" : `${type}`;
}

function isTemporal(type: ColumnType): boolean {
  return type === "date" || type === "timestamp" || type === "time";
}

function cellKey(cell: Cell | undefined): string {
  if (!cell) return "";
  return displayCell(cell).text;
}

function significantDigits(value: string): number {
  return value.replace(/^[-+]/, "").replace(/\./, "").replace(/^0+/, "").replace(/e.*$/i, "")
    .length;
}

function compareX(a: Cell | undefined, b: Cell | undefined): number {
  return a && b ? compareCells(a, b) : cellKey(a).localeCompare(cellKey(b));
}

export function buildChartModel(
  spec: ChartSpec,
  columns: readonly ResultColumn[],
  rows: readonly (readonly Cell[])[],
  options: { maxCategories?: number; totalRows?: number | undefined; truncated?: boolean } = {},
): ChartBuild {
  const maxCategories = options.maxCategories ?? DEFAULT_MAX_CATEGORIES;
  const xIndex = columns.findIndex((c) => c.id === spec.xColumnId);
  const yIndex = columns.findIndex((c) => c.id === spec.yColumnId);
  const seriesIndex = spec.seriesColumnId
    ? columns.findIndex((c) => c.id === spec.seriesColumnId)
    : -1;
  const scanner = new ColumnTypeScanner(columns);
  scanner.update({ loadedCount: rows.length, rowAt: (i) => rows[i] });
  const effective = scanner.columns();
  const xColumn = effective[xIndex];
  const yColumn = effective[yIndex];
  if (!xColumn || !yColumn || (spec.seriesColumnId && seriesIndex < 0)) {
    return refuse(
      "This chart refers to a column that is not in the result, so it cannot be drawn. Run the query again or pick other columns.",
    );
  }
  if (!isNumericType(yColumn.type)) {
    return refuse(
      `The column ${yColumn.name} is ${typeWord(yColumn.type)}, not a number, so it cannot be charted as a measure. Pick a numeric column.`,
    );
  }
  if (spec.chart === "line" && !isTemporal(xColumn.type) && !isNumericType(xColumn.type)) {
    return refuse(
      `A line needs a date or a number on the horizontal axis. ${xColumn.name} is ${typeWord(xColumn.type)}, so a bar chart fits better.`,
    );
  }
  if (xColumn.type === "json" || xColumn.type === "bytes" || xColumn.type === "unknown") {
    return refuse(
      `The column ${xColumn.name} is ${typeWord(xColumn.type)} and cannot label a chart.`,
    );
  }
  if (rows.length === 0) {
    return refuse("There are no rows to chart. A result with no rows is a neutral result.");
  }

  const notes: string[] = [];
  let skipped = 0;
  let wide = false;
  const byKey = new Map<
    string,
    { x: Cell | undefined; values: Map<string, { value: number; raw: string }> }
  >();
  const seriesNames: string[] = [];
  const yName = yColumn.name;

  for (const row of rows) {
    const yCell = row[yIndex];
    const xCell = row[xIndex];
    if (
      !yCell ||
      yCell.t === "null" ||
      !(yCell.t === "int" || yCell.t === "decimal" || yCell.t === "float")
    ) {
      skipped += 1;
      continue;
    }
    const value = Number(yCell.v);
    if (!Number.isFinite(value)) {
      skipped += 1;
      continue;
    }
    if (significantDigits(yCell.v) > 15) wide = true;
    const seriesName = seriesIndex >= 0 ? cellKey(row[seriesIndex]) : yName;
    if (!seriesNames.includes(seriesName)) seriesNames.push(seriesName);
    const key = cellKey(xCell);
    const entry = byKey.get(key) ?? { x: xCell, values: new Map() };
    if (entry.values.has(seriesName)) {
      return refuse(
        `More than one row has ${xColumn.name} ${key === "" ? "empty" : key}${seriesIndex >= 0 ? ` in ${seriesName}` : ""}. Add up or pick one value per ${xColumn.name} in the query, then chart it.`,
      );
    }
    entry.values.set(seriesName, { value, raw: yCell.v });
    byKey.set(key, entry);
  }

  if (byKey.size === 0)
    return refuse("None of the rows has a number in the measure, so there is nothing to draw.");
  const seriesLimit = spec.chart === "line" ? MAX_LINE_SERIES : MAX_SERIES;
  if (seriesNames.length > seriesLimit) {
    return refuse(
      `${spec.chart === "line" ? "Line charts" : "Bar charts"} show up to ${seriesLimit} series. This result has ${seriesNames.length}. Narrow it in the query.`,
    );
  }
  if (spec.chart === "bar" && byKey.size > maxCategories) {
    return refuse(
      `A bar chart shows up to ${maxCategories} categories. This result has ${formatCount(byKey.size)}. Add a LIMIT or group the rows, then chart it.`,
    );
  }
  if (options.totalRows !== undefined && options.totalRows > rows.length)
    notes.push(
      `Only the first ${formatCount(rows.length)} of ${formatCount(options.totalRows)} rows are drawn.`,
    );
  if (options.truncated)
    notes.push("The result was cut off at a limit, so the chart does not cover every row.");
  if (skipped > 0)
    notes.push(
      `${skipped} ${skipped === 1 ? "row has" : "rows have"} no number and ${skipped === 1 ? "is" : "are"} not drawn.`,
    );
  if (wide)
    notes.push(
      "Bars and lines are drawn at double precision. Labels and the table show the exact values.",
    );

  let entries = [...byKey.entries()];
  const temporalBar = spec.chart === "bar" && isTemporal(xColumn.type);
  if (spec.chart === "line" || temporalBar) {
    entries.sort((a, b) => compareX(a[1].x, b[1].x));
  } else {
    const total = (e: (typeof entries)[number]) =>
      [...e[1].values.values()].reduce((sum, v) => sum + v.value, 0);
    entries = entries.sort((a, b) => total(b) - total(a) || a[0].localeCompare(b[0]));
  }

  const categories = entries.map(([key]) => key);
  const hasNegative = entries.some(([, entry]) =>
    [...entry.values.values()].some((v) => v.value < 0),
  );
  // Once a result has negative values every sign is spelled out, so a gain reads +19 beside −3.
  const series: ChartSeries[] = seriesNames.map((name) => ({
    name,
    points: entries.map(([key, entry]) => {
      const found = entry.values.get(name);
      return {
        x: key,
        value: found?.value ?? Number.NaN,
        label: found ? signedNumber(found.raw, { plus: hasNegative }) : "",
      };
    }),
  }));

  // The largest line comes first, so the most distinct colours go to the lines people compare.
  if (spec.chart === "line") {
    const total = (one: ChartSeries) =>
      one.points.reduce((sum, p) => sum + (Number.isNaN(p.value) ? 0 : p.value), 0);
    series.sort((one, two) => total(two) - total(one));
  }

  const drawn = series.flatMap(({ name, points }) =>
    points.filter((p) => !Number.isNaN(p.value)).map((p) => ({ ...p, name })),
  );
  const high = drawn.reduce((one, two) => (two.value > one.value ? two : one));
  const low = drawn.reduce((one, two) => (two.value < one.value ? two : one));
  const describe = (p: (typeof drawn)[number]) =>
    [p.x, ...(series.length > 1 ? [p.name] : []), p.label].join(", ");
  const extremes = `Highest ${describe(high)}. Lowest ${describe(low)}.${hasNegative ? " Some values are negative." : ""}`;
  const measure = spec.measure.trim() === "" ? yName : spec.measure;
  const summary =
    spec.chart === "bar"
      ? `Bar chart. ${measure}, by ${xColumn.name}. ${categories.length} ${categories.length === 1 ? "category" : "categories"}${seriesNames.length > 1 ? `, ${seriesNames.length} series` : ""}. ${
          temporalBar ? `From ${categories[0]} to ${categories[categories.length - 1]}. ` : ""
        }${extremes}`
      : `Line chart. ${measure}, over ${xColumn.name}. ${categories.length} points from ${categories[0]} to ${categories[categories.length - 1]}${seriesNames.length > 1 ? `, ${seriesNames.length} series` : ""}. ${extremes}`;

  const table = {
    headers: [xColumn.name, ...series.map((s) => (seriesIndex >= 0 ? s.name : yName))],
    rows: categories.map((category, i) => [
      category,
      ...series.map((s) => s.points[i]?.label ?? ""),
    ]),
  };

  return {
    kind: "ok",
    model: {
      type: spec.chart,
      title: spec.title,
      measure,
      xName: xColumn.name,
      yName,
      categories,
      series,
      hasNegative,
      summary,
      notes,
      table,
    },
  };
}
