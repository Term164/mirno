import { counted } from "@mirno/views/plain";
import type { Area } from "./areas";

/** The range that is always told apart, in powers of ten. Less of a difference is drawn smaller. */
const DECADES = 2;

const about = new Intl.NumberFormat("en-US", { notation: "compact", maximumFractionDigits: 1 });

/** What the size of an area stands for. It is its tables where a database says nothing of rows. */
export const measureOf = (areas: readonly Area[]): "rows" | "tables" =>
  areas.some((area) => area.rows !== null && area.rows > 0) ? "rows" : "tables";

/** "12 tables, ~1.2M rows" */
export function holds(area: Area): string {
  const tables = counted(area.tables.length, "table", "tables");
  if (area.rows === null) return tables;
  return `${tables}, ~${about.format(area.rows)} ${area.rows === 1 ? "row" : "rows"}`;
}

/**
 * How large each area is drawn, from `smallest` to 1. Each step up to ten times as many counts the
 * same, because one table of a database often holds more than all the others.
 */
export function sizesOf(areas: readonly Area[], smallest: number): ReadonlyMap<string, number> {
  const measure = measureOf(areas);
  const power = ({ rows, tables }: Area) =>
    Math.log10(1 + (measure === "rows" ? (rows ?? 0) : tables.length));
  const powers = areas.map(power);
  const top = Math.max(...powers);
  const bottom = Math.min(...powers, top - DECADES);
  return new Map(
    areas.map((area) => [
      area.key,
      smallest + (1 - smallest) * ((power(area) - bottom) / (top - bottom)),
    ]),
  );
}
