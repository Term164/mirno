import type { ChartInput } from "./read";

/** The title, the measure and the notes, which every chart takes over from what was asked for. */
export function wordsOf({ spec, y, notes }: ChartInput) {
  const yName = y.column.name;
  const measure = spec.measure.trim() === "" ? yName : spec.measure;
  return { title: spec.title, measure, yName, notes };
}
