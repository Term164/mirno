/** A step of 1, 2, 2.5 or 5 times a power of ten that gives roughly the wanted number of parts. */
export function niceStep(range: number, parts: number): number {
  const rough = range / parts;
  const power = Math.pow(10, Math.floor(Math.log10(rough)));
  const fraction = rough / power;
  const factor =
    fraction <= 1 ? 1 : fraction <= 2 ? 2 : fraction <= 2.5 ? 2.5 : fraction <= 5 ? 5 : 10;
  return factor * power;
}

/** Takes off what adding up steps leaves behind, such as the end of 0.30000000000000004. */
export const tidy = (value: number): number => Number(value.toPrecision(12));

const numberFormat = new Intl.NumberFormat("en-US", { maximumFractionDigits: 20 });

export function axisNumber(value: number): string {
  const text = numberFormat.format(value);
  return text.startsWith("-") ? `−${text.slice(1)}` : text;
}

const TARGET_TICKS = 5;

/**
 * Axis ends that land on a rounded tick, so a value axis never stops at an odd number such as 19.
 * Zero is always inside the range. `padBelow` leaves room under negative bars for their labels.
 */
export function niceBounds(
  min: number,
  max: number,
  padBelow = 0,
  ticks = TARGET_TICKS,
): { min: number; max: number } {
  const low = Math.min(0, min);
  const high = Math.max(0, max);
  if (high === low) return { min: low, max: low + 1 };
  const step = niceStep(high - low, ticks);
  const rounded = (value: number) => Number(value.toFixed(10));
  const floor = (value: number) => rounded(Math.floor(value / step) * step);
  const ceil = (value: number) => rounded(Math.ceil(value / step) * step);
  const padded = low < 0 ? low - (high - low) * padBelow : low;
  return { min: floor(padded), max: ceil(high) };
}

export interface ValueAxis {
  low: number;
  high: number;
  ticks: number[];
}

/** The same axis with its ticks written out, for a chart that is drawn without the library. */
export function valueAxis(values: readonly number[], count: number): ValueAxis {
  const low = values.reduce((a, b) => Math.min(a, b), 0);
  const high = values.reduce((a, b) => Math.max(a, b), 0);
  const { min, max } = niceBounds(low, high, 0, count);
  const step = low === high ? 1 : niceStep(high - low, count);
  const parts = Math.round((max - min) / step);
  return {
    low: min,
    high: max,
    ticks: Array.from({ length: parts + 1 }, (_, i) => tidy(min + i * step)),
  };
}
