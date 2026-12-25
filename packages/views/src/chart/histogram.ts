import { defaults } from "@mirno/contracts";
import { counted, formatCount } from "../format/cell";
import type { HistogramModel } from "./model";
import { Refusal, readings, type ChartInput } from "./read";
import { axisNumber, niceStep, tidy } from "./ticks";
import { wordsOf } from "./words";

/** How often values of each size occur. The borders are round numbers. */
export function histogram(input: ChartInput): HistogramModel {
  const read = readings(input);
  const values = read.map((one) => one.value);
  const low = values.reduce((a, b) => Math.min(a, b));
  const high = values.reduce((a, b) => Math.max(a, b));
  if (!Number.isFinite(high - low))
    throw new Refusal("The values lie too far apart to be put into bars of one width.");
  const wanted = Math.min(
    defaults.charts.histogramBins,
    Math.max(1, Math.ceil(Math.sqrt(values.length))),
  );
  const whole = input.y.column.type === "int";
  const rough = high > low ? niceStep(high - low, wanted) : 1;
  const step = whole ? Math.max(1, Math.ceil(rough)) : rough;
  const first = Math.floor(low / step);
  const counts = new Array<number>(Math.floor(high / step) - first + 1).fill(0);
  for (const value of values) {
    const at = Math.floor(value / step) - first;
    counts[at] = (counts[at] ?? 0) + 1;
  }
  const bins = counts.map((count, at) => {
    const [from, to] = [tidy((first + at) * step), tidy((first + at + 1) * step)];
    // A step of one between whole numbers holds a single value, so that is its name.
    const label =
      whole && step === 1 ? axisNumber(from) : `${axisNumber(from)} to ${axisNumber(to)}`;
    return { from, to, label, count };
  });
  const words = wordsOf(input);
  if (bins.length > 1 && !(whole && step === 1))
    words.notes.push("A value on a border counts in the bar to its right.");
  const most = bins.reduce((a, b) => (b.count > a.count ? b : a));
  return {
    ...words,
    type: "histogram",
    bins,
    summary: `Histogram. ${words.measure}. ${counted(values.length, "value", "values")} from ${axisNumber(low)} to ${axisNumber(high)}, in ${counted(bins.length, "bar", "bars")}. Most are in ${most.label}, with ${formatCount(most.count)}.`,
    table: {
      headers: [words.yName, "Rows"],
      rows: bins.map((bin) => [bin.label, formatCount(bin.count)]),
    },
  };
}
