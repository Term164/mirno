import { defaults, type Cell, type ResultColumn } from "@mirno/contracts";
import { displayCell, tsvField, tsvHeader } from "../format/cell";
import { nextIndex } from "../keys";
import type { RowSource } from "./rows.svelte";

export interface CellPosition {
  row: number;
  col: number;
}

export interface Selection {
  anchor: CellPosition;
  focus: CellPosition;
}

export interface SelectionBounds {
  top: number;
  bottom: number;
  left: number;
  right: number;
}

export function boundsOf(selection: Selection): SelectionBounds {
  return {
    top: Math.min(selection.anchor.row, selection.focus.row),
    bottom: Math.max(selection.anchor.row, selection.focus.row),
    left: Math.min(selection.anchor.col, selection.focus.col),
    right: Math.max(selection.anchor.col, selection.focus.col),
  };
}

export function isSelected(bounds: SelectionBounds | null, row: number, col: number): boolean {
  return (
    bounds !== null &&
    row >= bounds.top &&
    row <= bounds.bottom &&
    col >= bounds.left &&
    col <= bounds.right
  );
}

export type NavigationKey =
  "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" | "Home" | "End" | "PageUp" | "PageDown";

export interface NavigationOptions {
  rows: number;
  cols: number;
  pageRows: number;
  /** Control or Command held. Home and End then jump to the first and last cell. */
  jump: boolean;
}

const clamp = (value: number, min: number, max: number) => Math.min(Math.max(value, min), max);

export function moveFocus(
  from: CellPosition,
  key: NavigationKey,
  options: NavigationOptions,
): CellPosition {
  const lastRow = Math.max(0, options.rows - 1);
  const lastCol = Math.max(0, options.cols - 1);
  switch (key) {
    case "ArrowUp":
    case "ArrowDown":
      return {
        row: nextIndex(from.row, key, { count: options.rows, axis: "vertical" }) ?? from.row,
        col: from.col,
      };
    case "ArrowLeft":
    case "ArrowRight":
      return {
        row: from.row,
        col: nextIndex(from.col, key, { count: options.cols, axis: "horizontal" }) ?? from.col,
      };
    case "Home":
      return { row: options.jump ? 0 : from.row, col: 0 };
    case "End":
      return { row: options.jump ? lastRow : from.row, col: lastCol };
    case "PageUp":
      return { row: clamp(from.row - options.pageRows, 0, lastRow), col: from.col };
    case "PageDown":
      return { row: clamp(from.row + options.pageRows, 0, lastRow), col: from.col };
  }
}

export interface ViewRows {
  /** View position to source row. Null when every row is shown in source order. */
  order: readonly number[] | null;
  count: number;
}

export function viewRow(view: ViewRows, position: number): number {
  return view.order ? (view.order[position] ?? -1) : position;
}

/* ---------- Sorting ---------- */

export type SortDirection = "asc" | "desc";
export interface SortState {
  col: number;
  direction: SortDirection;
}

export function nextSort(current: SortState | null, col: number): SortState | null {
  if (!current || current.col !== col) return { col, direction: "asc" };
  if (current.direction === "asc") return { col, direction: "desc" };
  return null;
}

interface DecimalParts {
  negative: boolean;
  whole: string;
  fraction: string;
}

function parseDecimal(value: string): DecimalParts | null {
  const match = /^\s*([+-]?)(\d*)(?:\.(\d*))?\s*$/.exec(value);
  if (!match || (match[2] === "" && (match[3] ?? "") === "")) return null;
  const whole = (match[2] ?? "").replace(/^0+(?=\d)/, "") || "0";
  const fraction = (match[3] ?? "").replace(/0+$/, "");
  const zero = whole === "0" && fraction === "";
  return { negative: match[1] === "-" && !zero, whole, fraction };
}

/** Exact comparison of integer and decimal strings of any length. */
export function compareDecimalStrings(a: string, b: string): number {
  const x = parseDecimal(a);
  const y = parseDecimal(b);
  if (!x || !y) return a.localeCompare(b);
  if (x.negative !== y.negative) return x.negative ? -1 : 1;
  const sign = x.negative ? -1 : 1;
  if (x.whole.length !== y.whole.length) return (x.whole.length < y.whole.length ? -1 : 1) * sign;
  if (x.whole !== y.whole) return (x.whole < y.whole ? -1 : 1) * sign;
  const width = Math.max(x.fraction.length, y.fraction.length);
  const fx = x.fraction.padEnd(width, "0");
  const fy = y.fraction.padEnd(width, "0");
  if (fx === fy) return 0;
  return (fx < fy ? -1 : 1) * sign;
}

const EXACT = { escape: false } as const;
const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "base" });

/** Orders two non-null cells of one column. */
export function compareCells(a: Cell, b: Cell): number {
  if ((a.t === "int" || a.t === "decimal") && (b.t === "int" || b.t === "decimal")) {
    return compareDecimalStrings(a.v, b.v);
  }
  if (a.t === "float" && b.t === "float") {
    const x = Number(a.v);
    const y = Number(b.v);
    if (Number.isNaN(x) || Number.isNaN(y)) return collator.compare(a.v, b.v);
    return x === y ? 0 : x < y ? -1 : 1;
  }
  if (a.t === "bool" && b.t === "bool") return Number(a.v) - Number(b.v);
  if (a.t === "bytes" && b.t === "bytes") return a.size - b.size;
  return collator.compare(displayCell(a, EXACT).text, displayCell(b, EXACT).text);
}

export interface FilterState {
  text: string;
  /** Column index, or null for every column. */
  col: number | null;
}

export function rowMatches(row: readonly Cell[], filter: FilterState): boolean {
  const needle = filter.text.trim().toLocaleLowerCase();
  if (needle === "") return true;
  const test = (cell: Cell | undefined): boolean => {
    if (!cell) return false;
    const display = displayCell(cell, EXACT);
    return display.text.toLocaleLowerCase().includes(needle);
  };
  if (filter.col !== null) return test(row[filter.col]);
  return row.some((cell) => test(cell));
}

/**
 * Builds the view over loaded rows only. Rows that have not arrived are left out because they
 * cannot be compared; the grid says so beside the controls.
 */
export function buildView(
  source: Pick<RowSource, "rowCount" | "rowAt">,
  sort: SortState | null,
  filter: FilterState | null,
): ViewRows {
  const filtering = filter !== null && filter.text.trim() !== "";
  if (!sort && !filtering) return { order: null, count: source.rowCount };
  const kept: number[] = [];
  for (let i = 0; i < source.rowCount; i += 1) {
    const row = source.rowAt(i);
    if (!row) continue;
    if (filtering && filter && !rowMatches(row, filter)) continue;
    kept.push(i);
  }
  if (sort) {
    const sign = sort.direction === "asc" ? 1 : -1;
    const decorated = kept.map((index) => ({ index, cell: source.rowAt(index)?.[sort.col] }));
    decorated.sort((x, y) => {
      const xNull = !x.cell || x.cell.t === "null";
      const yNull = !y.cell || y.cell.t === "null";
      if (xNull || yNull) return xNull === yNull ? x.index - y.index : xNull ? 1 : -1;
      const result = compareCells(x.cell as Cell, y.cell as Cell) * sign;
      return result !== 0 ? result : x.index - y.index;
    });
    return { order: decorated.map((entry) => entry.index), count: decorated.length };
  }
  // Every row where it was is no order of its own.
  return { order: kept.length === source.rowCount ? null : kept, count: kept.length };
}

/** Whether two views show the same rows in the same places. */
export function sameOrder(a: readonly number[] | null, b: readonly number[] | null): boolean {
  if (a === b) return true;
  return a !== null && b !== null && a.length === b.length && a.every((row, at) => row === b[at]);
}

/* ---------- Copy ---------- */

export interface CopyResult {
  text: string;
  rows: number;
  cols: number;
  /** Some values were previews or placeholders rather than the stored value. */
  incomplete: boolean;
  /** Some text, JSON or header starts with = + - @, a tab or a carriage return. */
  formulaRisk: boolean;
}

export function selectionToTsv(
  bounds: SelectionBounds,
  columns: readonly ResultColumn[],
  source: Pick<RowSource, "rowAt">,
  view: ViewRows,
  options: { headers: boolean; spreadsheet?: boolean },
): CopyResult {
  const lines: string[] = [];
  let incomplete = false;
  let formulaRisk = false;
  const spreadsheet = options.spreadsheet === true;
  if (options.headers) {
    const names: string[] = [];
    for (let c = bounds.left; c <= bounds.right; c += 1) {
      const header = tsvHeader(columns[c]?.name ?? "", { spreadsheet });
      if (header.risky) formulaRisk = true;
      names.push(header.text);
    }
    lines.push(names.join("\t"));
  }
  for (let r = bounds.top; r <= bounds.bottom; r += 1) {
    const row = source.rowAt(viewRow(view, r));
    const fields: string[] = [];
    for (let c = bounds.left; c <= bounds.right; c += 1) {
      const cell = row?.[c];
      if (!cell) {
        incomplete = true;
        fields.push("");
        continue;
      }
      const field = tsvField(cell, { spreadsheet });
      if (field.incomplete) incomplete = true;
      if (field.risky) formulaRisk = true;
      fields.push(field.text);
    }
    lines.push(fields.join("\t"));
  }
  return {
    text: lines.join("\n"),
    rows: bounds.bottom - bounds.top + 1,
    cols: bounds.right - bounds.left + 1,
    incomplete,
    formulaRisk,
  };
}

/* ---------- Widths ---------- */

export const MIN_COLUMN_WIDTH = defaults.grid.minColumnPx;
export const MAX_COLUMN_WIDTH = defaults.grid.maxColumnPx;
const CHARACTER_WIDTH = 7.6;
const CELL_PADDING = 28;

export function clampWidth(width: number): number {
  return Math.round(Math.min(MAX_COLUMN_WIDTH, Math.max(MIN_COLUMN_WIDTH, width)));
}

/** The widths with one column set, within the limits. */
export function withWidth(widths: readonly number[], col: number, width: number): number[] {
  const next = [...widths];
  next[col] = clampWidth(width);
  return next;
}

/**
 * Starting widths from the header and a sample of loaded rows. One long value does not push the
 * other columns off the screen: a column starts no wider than `widest`, and fitting it by hand may
 * go up to the largest width.
 */
export function initialWidths(
  columns: readonly ResultColumn[],
  source: RowSource,
  sample = 60,
  widest: number = defaults.grid.initialMaxColumnPx,
): number[] {
  return columns.map((column, c) => {
    let longest = Math.max(column.name.length + 4, column.databaseType.length);
    const limit = Math.min(sample, source.rowCount);
    for (let r = 0; r < limit; r += 1) {
      const cell = source.rowAt(r)?.[c];
      if (cell) longest = Math.max(longest, Math.min(displayCell(cell).text.length, 60));
    }
    return clampWidth(Math.min(longest * CHARACTER_WIDTH + CELL_PADDING, widest));
  });
}

/* ---------- JSON ---------- */

/**
 * Re-indents JSON text without parsing numbers, so 64-bit integers and long decimals keep every
 * digit. Returns the input unchanged when it is not well formed.
 */
export function prettyJson(source: string): string {
  let out = "";
  let depth = 0;
  let inString = false;
  const indent = () => "  ".repeat(depth);
  const stack: string[] = [];
  for (let i = 0; i < source.length; i += 1) {
    const ch = source[i] as string;
    if (inString) {
      out += ch;
      if (ch === "\\") {
        out += source[i + 1] ?? "";
        i += 1;
      } else if (ch === '"') {
        inString = false;
      }
      continue;
    }
    if (ch === '"') {
      inString = true;
      out += ch;
    } else if (ch === "{" || ch === "[") {
      const close = ch === "{" ? "}" : "]";
      let j = i + 1;
      while (j < source.length && /\s/.test(source[j] as string)) j += 1;
      if (source[j] === close) {
        out += ch + close;
        i = j;
      } else {
        stack.push(close);
        depth += 1;
        out += `${ch}\n${indent()}`;
      }
    } else if (ch === "}" || ch === "]") {
      if (stack.pop() !== ch) return source;
      depth -= 1;
      out += `\n${indent()}${ch}`;
    } else if (ch === ",") {
      out += `,\n${indent()}`;
    } else if (ch === ":") {
      out += ": ";
    } else if (!/\s/.test(ch)) {
      out += ch;
    }
  }
  return inString || stack.length > 0 ? source : out;
}
