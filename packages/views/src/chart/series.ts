import { defaults, type Cell, type ChartType } from "@mirno/contracts";
import { formatCount, isNumericType, signedNumber } from "../format/cell";
import type { ChartWords } from "./model";
import {
  Refusal,
  cellKey,
  compareX,
  counted,
  isTemporal,
  readings,
  typeWord,
  type ChartInput,
} from "./read";
import { wordsOf } from "./words";

export interface ChartPoint {
  /** Category text, or the x value of a line. */
  x: string;
  /** Plotted value. Double precision, so only for positions. In a share it is a percentage. */
  value: number;
  /** Exact value with a true minus sign, for labels and the table. */
  label: string;
}

export interface ChartSeries {
  name: string;
  points: ChartPoint[];
}

type Compared = Extract<ChartType, "line" | "area" | "bar" | "stacked" | "share">;

/** Values compared by category or over time, in one series or a few. */
export interface SeriesModel extends ChartWords {
  type: Compared;
  xName: string;
  /** Categories in drawing order. Over time, the x values in time order. */
  categories: string[];
  overTime: boolean;
  series: ChartSeries[];
  hasNegative: boolean;
}

const { categoriesMax, barSeriesMax, lineSeriesMax, stackSeriesMax } = defaults.charts;

const KINDS: Readonly<Record<Compared, { name: string; many: string; seriesMax: number }>> = {
  line: { name: "Line chart", many: "Line charts", seriesMax: lineSeriesMax },
  area: { name: "Area chart", many: "Area charts", seriesMax: stackSeriesMax },
  bar: { name: "Bar chart", many: "Bar charts", seriesMax: barSeriesMax },
  stacked: { name: "Stacked bar chart", many: "Stacked bars", seriesMax: stackSeriesMax },
  share: { name: "Bar chart of shares", many: "Bars of shares", seriesMax: stackSeriesMax },
};

interface Entry {
  key: string;
  x: Cell | undefined;
  values: Map<string, { value: number; raw: string }>;
}

const sum = (entry: Entry): number =>
  [...entry.values.values()].reduce((total, one) => total + one.value, 0);

const percent = new Intl.NumberFormat("en-US", {
  minimumFractionDigits: 1,
  maximumFractionDigits: 1,
});

/** One entry for each x value, with the value of each series in it. */
function entriesOf(input: ChartInput): { entries: Entry[]; names: string[] } {
  const { x, series, y } = input;
  const byKey = new Map<string, Entry>();
  const names = new Set<string>();
  const xName = x?.column.name ?? "";
  for (const { row, value, raw } of readings(input)) {
    const name = series ? cellKey(row[series.at]) : y.column.name;
    names.add(name);
    const cell = x ? row[x.at] : undefined;
    const key = cellKey(cell);
    const entry = byKey.get(key) ?? { key, x: cell, values: new Map() };
    if (entry.values.has(name)) {
      throw new Refusal(
        `More than one row has ${xName} ${key === "" ? "empty" : key}${series ? ` in ${name}` : ""}. Add up or pick one value per ${xName} in the query, then chart it.`,
      );
    }
    entry.values.set(name, { value, raw });
    byKey.set(key, entry);
  }
  return { entries: [...byKey.values()], names: [...names] };
}

export function compared(input: ChartInput, type: Compared): SeriesModel {
  const xColumn = input.x?.column;
  if (!xColumn) throw new Refusal("This chart needs a column to compare by.");
  const kind = KINDS[type];
  const along = type === "line" || type === "area";
  if (along && !isTemporal(xColumn.type) && !isNumericType(xColumn.type)) {
    throw new Refusal(
      `${type === "line" ? "A line" : "An area"} needs a date or a number on the horizontal axis. ${xColumn.name} is ${typeWord(xColumn.type)}, so a bar chart fits better.`,
    );
  }
  const { entries, names } = entriesOf(input);
  if (names.length > kind.seriesMax) {
    throw new Refusal(
      `${kind.many} show up to ${kind.seriesMax} series. This result has ${formatCount(names.length)}. Narrow it in the query${type === "line" || type === "bar" ? "" : ", or add up the smaller ones as one"}.`,
    );
  }
  if (!along && entries.length > categoriesMax) {
    throw new Refusal(
      `A bar chart shows up to ${categoriesMax} categories. This result has ${formatCount(entries.length)}. Add a LIMIT or group the rows, then chart it.`,
    );
  }
  const hasNegative = entries.some((entry) =>
    [...entry.values.values()].some((one) => one.value < 0),
  );
  const adds = type === "stacked" || type === "share" || (type === "area" && names.length > 1);
  if (adds && hasNegative) {
    throw new Refusal(
      "Some values are negative, so they do not add up to a whole. A bar chart or a line shows them side by side.",
    );
  }
  if (type === "area" && adds && entries.some((entry) => entry.values.size < names.length)) {
    input.notes.push("Where a value is missing, the stack is drawn as if it were zero.");
  }

  const overTime = along || isTemporal(xColumn.type);
  if (overTime) entries.sort((a, b) => compareX(a.x, b.x));
  else entries.sort((a, b) => sum(b) - sum(a) || a.key.localeCompare(b.key));

  // Once a result has negative values every sign is spelled out, so a gain reads +19 beside −3.
  const pointOf = (entry: Entry, name: string): ChartPoint => {
    const found = entry.values.get(name);
    if (!found) return { x: entry.key, value: Number.NaN, label: "" };
    if (type !== "share")
      return {
        x: entry.key,
        value: found.value,
        label: signedNumber(found.raw, { plus: hasNegative }),
      };
    const whole = sum(entry);
    const value = whole === 0 ? 0 : (found.value / whole) * 100;
    return { x: entry.key, value, label: `${percent.format(value)}%` };
  };
  const series: ChartSeries[] = names.map((name) => ({
    name,
    points: entries.map((entry) => pointOf(entry, name)),
  }));
  // The largest line comes first, so the most distinct colours go to the lines people compare.
  if (type !== "bar") {
    const total = (one: ChartSeries) =>
      one.points.reduce((all, p) => all + (Number.isNaN(p.value) ? 0 : p.value), 0);
    series.sort((one, two) => total(two) - total(one));
  }

  const words = wordsOf(input);
  const categories = entries.map((entry) => entry.key);
  const drawn = series.flatMap(({ name, points }) =>
    points.filter((p) => !Number.isNaN(p.value)).map((p) => ({ ...p, name })),
  );
  const high = drawn.reduce((one, two) => (two.value > one.value ? two : one));
  const low = drawn.reduce((one, two) => (two.value < one.value ? two : one));
  const describe = (p: (typeof drawn)[number]) =>
    [p.x, ...(series.length > 1 ? [p.name] : []), p.label].join(", ");
  const span = `from ${categories[0]} to ${categories.at(-1)}`;
  const facts = [
    along
      ? `${counted(categories.length, "point", "points")} ${span}`
      : `${counted(categories.length, "category", "categories")}${overTime ? ` ${span}` : ""}`,
    ...(series.length > 1 ? [`${series.length} series`] : []),
  ].join(", ");
  const summary = `${kind.name}. ${words.measure}, ${along ? "over" : "by"} ${xColumn.name}. ${facts}. Highest ${describe(high)}. Lowest ${describe(low)}.${hasNegative ? " Some values are negative." : ""}`;

  // A share is only half of the truth, so the table has the values it was worked out from too.
  const cellOf = (one: ChartSeries, at: number): string => {
    const label = one.points[at]?.label ?? "";
    const raw = entries[at]?.values.get(one.name)?.raw;
    return type === "share" && raw !== undefined ? `${label} (${signedNumber(raw)})` : label;
  };
  return {
    ...words,
    type,
    xName: xColumn.name,
    categories,
    overTime,
    series,
    hasNegative,
    summary,
    table: {
      headers: [xColumn.name, ...series.map((one) => (input.series ? one.name : words.yName))],
      rows: categories.map((category, at) => [category, ...series.map((one) => cellOf(one, at))]),
    },
  };
}
