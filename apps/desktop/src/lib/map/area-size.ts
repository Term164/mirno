import { defaults } from "@mirno/contracts";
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

/** A little wider than high, as a window is. */
const WIDER = 1.25;

export interface AreaGrid {
  columns: number;
  cellWidthPx: number;
  cellHeightPx: number;
  gapXPx: number;
  gapYPx: number;
  /** How large the smallest area is, as a part of its cell. */
  smallest: number;
  /** Whether they are drawn small, with their name and their number of tables only. */
  compact: boolean;
}

/** How this many areas stand in a pane of this width. They are small where many would be below it. */
export function gridOf(count: number, roomPx: number): AreaGrid {
  const { marginPx, areas } = defaults.map;
  const wanted = Math.ceil(Math.sqrt(count) * WIDER);
  const columnsOf = ({ cellWidthPx, gapXPx }: { cellWidthPx: number; gapXPx: number }) => {
    const fitting = Math.floor((roomPx - marginPx * 2 + gapXPx) / (cellWidthPx + gapXPx));
    return Math.max(1, Math.min(wanted, fitting));
  };
  const columns = columnsOf(areas);
  const compact = Math.ceil(count / columns) > areas.rowsMax;
  const { cellWidthPx, cellHeightPx, gapXPx, gapYPx, smallest } = compact ? areas.compact : areas;
  return {
    columns: compact ? columnsOf(areas.compact) : columns,
    cellWidthPx,
    cellHeightPx,
    gapXPx,
    gapYPx,
    smallest,
    compact,
  };
}
