import type { Cell, ChartSpec, ColumnType, ResultColumn } from "@mirno/contracts";
import { displayCell, formatCount } from "../format/cell";
import { compareCells } from "../grid/model";

/** What every kind of chart reads its rows with. */

/** Why a chart cannot be drawn, in words for the person. Thrown inside, answered as a refusal. */
export class Refusal extends Error {}

export interface ChartInput {
  spec: ChartSpec;
  rows: readonly (readonly Cell[])[];
  /** The columns with the type their values have, and where they stand in a row. */
  x: Place | null;
  y: Place;
  series: Place | null;
  /** What the person has to know about the drawing. A reader adds to it. */
  notes: string[];
}

export interface Place {
  at: number;
  column: ResultColumn;
}

/** A number of a row: where it is drawn, and how the database wrote it. */
export interface Reading {
  row: readonly Cell[];
  value: number;
  raw: string;
}

/** Past this many digits a position on the plot is not the exact value. */
const DOUBLE_DIGITS = 15;

export function typeWord(type: ColumnType): string {
  return type === "unknown" ? "of an unknown type" : `${type}`;
}

export function isTemporal(type: ColumnType): boolean {
  return type === "date" || type === "timestamp" || type === "time";
}

export function cellKey(cell: Cell | undefined): string {
  if (!cell) return "";
  return displayCell(cell).text;
}

export function compareX(a: Cell | undefined, b: Cell | undefined): number {
  return a && b ? compareCells(a, b) : cellKey(a).localeCompare(cellKey(b));
}

export const counted = (count: number, one: string, many: string): string =>
  `${formatCount(count)} ${count === 1 ? one : many}`;

function significantDigits(value: string): number {
  return value.replace(/^[-+]/, "").replace(/\./, "").replace(/^0+/, "").replace(/e.*$/i, "")
    .length;
}

/** The rows that have a number in the measure. The others are counted in a note. */
export function readings({ rows, y, notes }: ChartInput): Reading[] {
  const found: Reading[] = [];
  let wide = false;
  for (const row of rows) {
    const cell = row[y.at];
    if (cell?.t !== "int" && cell?.t !== "decimal" && cell?.t !== "float") continue;
    const value = Number(cell.v);
    if (!Number.isFinite(value)) continue;
    if (significantDigits(cell.v) > DOUBLE_DIGITS) wide = true;
    found.push({ row, value, raw: cell.v });
  }
  if (found.length === 0)
    throw new Refusal("None of the rows has a number in the measure, so there is nothing to draw.");
  const skipped = rows.length - found.length;
  if (skipped > 0)
    notes.push(
      `${counted(skipped, "row has", "rows have")} no number and ${skipped === 1 ? "is" : "are"} not drawn.`,
    );
  if (wide)
    notes.push("The drawing has double precision. Labels and the table show the exact values.");
  return found;
}
