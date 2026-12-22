/** Turns a result and a validated chart spec into numbers to draw. No drawing happens here. */

import type { Cell } from "@mirno/contracts";
import { cellNumber, cellText } from "./format";
import type { ViewResult } from "./model";

const NULL_CELL: Cell = { t: "null" };

function at(row: Cell[], index: number): Cell {
  return row[index] ?? NULL_CELL;
}

export interface BarDatum {
  label: string;
  value: number;
}

export interface BarModel {
  kind: "bar";
  data: BarDatum[];
  /** Left edge of the value axis, never above zero. */
  min: number;
  /** Right edge of the value axis, never below zero. */
  max: number;
}

export interface LineSeries {
  name: string;
  /** One entry per x label. Null where the series has no row. */
  values: (number | null)[];
}

export interface LineModel {
  kind: "line";
  labels: string[];
  series: LineSeries[];
  /** Top of the value axis. The axis always starts at zero. */
  max: number;
}

export type ChartModel = BarModel | LineModel;

/** The lowest value, highest value and a "nice" axis maximum. */
export function niceMax(value: number): number {
  if (value <= 0) return 1;
  const exponent = Math.floor(Math.log10(value));
  const base = 10 ** exponent;
  for (const step of [1, 2, 2.5, 5, 10]) {
    if (value <= step * base) return step * base;
  }
  return 10 * base;
}

export function buildChart(result: ViewResult): ChartModel | null {
  const spec = result.chart;
  if (spec === null) return null;
  const x = result.columns.findIndex((c) => c.id === spec.xColumnId);
  const y = result.columns.findIndex((c) => c.id === spec.yColumnId);
  const s =
    spec.seriesColumnId === undefined
      ? -1
      : result.columns.findIndex((c) => c.id === spec.seriesColumnId);
  if (x < 0 || y < 0) return null;

  if (spec.chart === "bar") {
    const data: BarDatum[] = [];
    for (const row of result.rows) {
      const value = cellNumber(at(row, y));
      if (value === null) continue;
      data.push({ label: cellText(at(row, x)), value });
    }
    if (data.length === 0) return null;
    // A sorted comparison reads best from the largest value down.
    data.sort((a, b) => b.value - a.value || a.label.localeCompare(b.label));
    const values = data.map((d) => d.value);
    return { kind: "bar", data, min: Math.min(0, ...values), max: Math.max(0, ...values) };
  }

  const labels: string[] = [];
  const seriesNames: string[] = [];
  for (const row of result.rows) {
    const label = cellText(at(row, x));
    if (!labels.includes(label)) labels.push(label);
    const name = s < 0 ? spec.title : cellText(at(row, s));
    if (!seriesNames.includes(name)) seriesNames.push(name);
  }
  const series: LineSeries[] = seriesNames.map((name) => ({
    name,
    values: labels.map(() => null),
  }));
  let top = 0;
  for (const row of result.rows) {
    const value = cellNumber(at(row, y));
    if (value === null) continue;
    const name = s < 0 ? spec.title : cellText(at(row, s));
    const target = series[seriesNames.indexOf(name)];
    const slot = labels.indexOf(cellText(at(row, x)));
    if (target === undefined || slot < 0) continue;
    target.values[slot] = value;
    top = Math.max(top, value);
  }
  if (labels.length === 0 || series.length === 0) return null;
  return { kind: "line", labels, series, max: niceMax(top) };
}

/** Spoken description of a chart: what it shows and how big it is. */
export function describeChart(model: ChartModel, title: string, measure: string): string {
  if (model.kind === "bar") {
    return `${title}. Bar chart, ${model.data.length} ${model.data.length === 1 ? "bar" : "bars"}. ${measure}. The table view has every value.`;
  }
  const names = model.series.map((s) => s.name).join(", ");
  return `${title}. Line chart, ${model.series.length} series: ${names}. ${model.labels.length} points each. ${measure}. The table view has every value.`;
}
