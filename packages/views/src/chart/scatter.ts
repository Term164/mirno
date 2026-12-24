import { defaults, type Cell } from "@mirno/contracts";
import { formatCount, isNumericType, signedNumber } from "../format/cell";
import type { ScatterModel, ScatterPoint } from "./model";
import { Refusal, cellKey, counted, readings, typeWord, type ChartInput } from "./read";
import { wordsOf } from "./words";

const { scatterPointsMax, scatterSeriesMax } = defaults.charts;

const ZONED = /(Z|[+-]\d{2}:?\d{2})$/;

/** A date or time as milliseconds. Without a zone it is read as UTC, never as local time. */
export function timeOf(text: string): number {
  const iso = text.trim().replace(" ", "T");
  return Date.parse(!iso.includes("T") || ZONED.test(iso) ? iso : `${iso}Z`);
}

/** One dot for each row: how two numbers go together. */
export function scatter(input: ChartInput): ScatterModel {
  const { x, series } = input;
  if (!x) throw new Refusal("This chart needs a column for the horizontal axis.");
  const overTime = x.column.type === "date" || x.column.type === "timestamp";
  if (!overTime && !isNumericType(x.column.type)) {
    throw new Refusal(
      `A scatter chart needs a number or a date on both axes. ${x.column.name} is ${typeWord(x.column.type)}, so a bar chart fits better.`,
    );
  }
  const position = (cell: Cell | undefined): number => {
    if (!cell || cell.t === "null") return Number.NaN;
    const text = cellKey(cell);
    return overTime ? timeOf(text) : "v" in cell ? Number(cell.v) : Number.NaN;
  };
  const words = wordsOf(input);
  const groups = new Map<string, ScatterPoint[]>();
  let unplaced = 0;
  let count = 0;
  for (const { row, value, raw } of readings(input)) {
    const cell = row[x.at];
    const at = position(cell);
    if (!Number.isFinite(at)) {
      unplaced += 1;
      continue;
    }
    const name = series ? cellKey(row[series.at]) : words.yName;
    const xLabel = overTime ? cellKey(cell) : signedNumber(cellKey(cell));
    const points = groups.get(name) ?? [];
    points.push({ x: at, y: value, xLabel, yLabel: signedNumber(raw) });
    groups.set(name, points);
    count += 1;
  }
  if (count === 0)
    throw new Refusal(
      `None of the rows has a value in ${x.column.name}, so there is nothing to draw.`,
    );
  if (groups.size > scatterSeriesMax) {
    throw new Refusal(
      `A scatter chart tells up to ${scatterSeriesMax} groups apart. This result has ${formatCount(groups.size)}. Narrow it in the query.`,
    );
  }
  if (count > scatterPointsMax) {
    throw new Refusal(
      `A scatter chart shows up to ${formatCount(scatterPointsMax)} points. This result has ${formatCount(count)}. Group the rows, or take a sample in the query.`,
    );
  }
  if (unplaced > 0)
    words.notes.push(
      `${counted(unplaced, "row has", "rows have")} no value in ${x.column.name} and ${unplaced === 1 ? "is" : "are"} not drawn.`,
    );
  const all = [...groups.values()].flat();
  const ends = (by: "x" | "y", label: "xLabel" | "yLabel") => {
    const low = all.reduce((a, b) => (b[by] < a[by] ? b : a));
    const high = all.reduce((a, b) => (b[by] > a[by] ? b : a));
    return `from ${low[label]} to ${high[label]}`;
  };
  return {
    ...words,
    type: "scatter",
    xName: x.column.name,
    overTime,
    groups: [...groups].map(([name, points]) => ({ name, points })),
    summary: `Scatter chart. ${words.measure}, against ${x.column.name}. ${counted(count, "point", "points")}${groups.size > 1 ? ` in ${groups.size} groups` : ""}. ${x.column.name} ${ends("x", "xLabel")}, ${words.yName} ${ends("y", "yLabel")}.`,
    table: {
      headers: [x.column.name, words.yName, ...(series ? [series.column.name] : [])],
      rows: [...groups].flatMap(([name, points]) =>
        points.map((p) => [p.xLabel, p.yLabel, ...(series ? [name] : [])]),
      ),
    },
  };
}
