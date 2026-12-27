import { defaults, type Cell } from "@mirno/contracts";
import { formatCount, isNumericType, signedNumber } from "../format/cell";
import type { HeatmapModel } from "./model";
import {
  Refusal,
  cellKey,
  compareX,
  isTemporal,
  readings,
  type ChartInput,
  type Place,
  type Reading,
} from "./read";
import { wordsOf } from "./words";

const { heatmapColumnsMax, heatmapRowsMax } = defaults.charts;

/**
 * The labels of one side. Dates and numbers are put in order. Words stay as the query has them,
 * because only the query knows that Monday comes before Tuesday.
 */
function sideOf(read: readonly Reading[], place: Place): string[] {
  const found = new Map<string, Cell | undefined>();
  for (const { row } of read) {
    const cell = row[place.at];
    if (!found.has(cellKey(cell))) found.set(cellKey(cell), cell);
  }
  const sides = [...found];
  const { type } = place.column;
  if (isTemporal(type) || isNumericType(type)) sides.sort((a, b) => compareX(a[1], b[1]));
  return sides.map(([key]) => key);
}

/** One value for each pair of two columns, as a shade. */
export function heatmap(input: ChartInput): HeatmapModel {
  const { x, series } = input;
  if (!x || !series) throw new Refusal("A heatmap needs two columns to compare by.");
  const read = readings(input);
  const columns = sideOf(read, x);
  const rows = sideOf(read, series);
  if (columns.length > heatmapColumnsMax || rows.length > heatmapRowsMax) {
    throw new Refusal(
      `A heatmap shows up to ${heatmapColumnsMax} columns and ${heatmapRowsMax} rows. This result has ${formatCount(columns.length)} and ${formatCount(rows.length)}. Group the rows, then chart it.`,
    );
  }
  const hasNegative = read.some((one) => one.value < 0);
  const cells = new Map<string, HeatmapModel["cells"][number]>();
  for (const { row, value, raw } of read) {
    const column = columns.indexOf(cellKey(row[x.at]));
    const line = rows.indexOf(cellKey(row[series.at]));
    const key = `${column}/${line}`;
    if (cells.has(key)) {
      throw new Refusal(
        `More than one row has ${x.column.name} ${columns[column]} and ${series.column.name} ${rows[line]}. Add up or pick one value for each pair in the query, then chart it.`,
      );
    }
    cells.set(key, { column, row: line, value, label: signedNumber(raw, { plus: hasNegative }) });
  }
  const all = [...cells.values()];
  const low = all.reduce((a, b) => (b.value < a.value ? b : a));
  const high = all.reduce((a, b) => (b.value > a.value ? b : a));
  const at = (cell: typeof low) => `${columns[cell.column]}, ${rows[cell.row]}, ${cell.label}`;
  const words = wordsOf(input);
  words.notes.push(
    hasNegative
      ? "Values below and above zero have two colours. The stronger the colour, the further from zero."
      : `The stronger the colour, the higher the value, from ${low.label} to ${high.label}.`,
  );
  if (all.length < columns.length * rows.length)
    words.notes.push("An empty field has no row in the result.");
  return {
    ...words,
    type: "heatmap",
    xName: x.column.name,
    columns,
    rows,
    cells: all,
    low: low.value,
    high: high.value,
    summary: `Heatmap. ${words.measure}, by ${x.column.name} and ${series.column.name}. ${columns.length} by ${rows.length} fields. Highest ${at(high)}. Lowest ${at(low)}.`,
    table: {
      headers: [series.column.name, ...columns],
      rows: rows.map((name, line) => [
        name,
        ...columns.map((_, column) => cells.get(`${column}/${line}`)?.label ?? ""),
      ]),
    },
  };
}
