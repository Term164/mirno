/** The value axis of a line chart. */

export interface Axis {
  low: number;
  high: number;
  ticks: number[];
}

const STEPS = [1, 2, 2.5, 5, 10];

function niceStep(value: number): number {
  const base = 10 ** Math.floor(Math.log10(value));
  return base * (STEPS.find((step) => value <= step * base) ?? 10);
}

/** Always has zero in it, and round numbers at about `count` even distances. */
export function axisFor(values: readonly number[], count: number): Axis {
  let low = 0;
  let high = 0;
  for (const value of values) {
    low = Math.min(low, value);
    high = Math.max(high, value);
  }
  if (low === high) high = 1;
  const step = niceStep((high - low) / count);
  const from = Math.floor(low / step);
  const to = Math.ceil(high / step);
  const ticks = Array.from({ length: to - from + 1 }, (_, i) => (from + i) * step);
  return { low: from * step, high: to * step, ticks };
}
