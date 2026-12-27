import type { Cell, ResultEditing } from "@mirno/contracts";
import { SvelteMap } from "svelte/reactivity";
import { copyText } from "../format/cell";
import {
  BINARY,
  CHECKING_EDITING,
  EDITS_BEFORE_DELETING,
  MIXED_LINE_BREAKS,
  NOT_LOADED,
  NOT_SHOWN_IN_FULL,
  NOT_SUPPORTED,
} from "./announce";
import type { RowSource } from "./rows.svelte";

/** A new value for one cell. `row` counts from zero over the whole result, `null` is NULL. */
export interface EditedCell {
  readonly row: number;
  readonly col: number;
  readonly value: string | null;
}

/** What the grid needs to let a person edit cells. Without it the grid only reads. */
export interface GridEditing {
  /** What the service says about this result. `null` until it answered. */
  rules: ResultEditing | null;
  edits: CellEdits;
  /** Asks for the deletion of rows, counted from zero over the whole result. It is reviewed first. */
  onDelete?: ((rows: readonly number[]) => void) | undefined;
}

const LINE_BREAK = /\r\n|\r|\n/g;

const lineBreaksIn = (text: string): string[] => [...new Set(text.match(LINE_BREAK))];

/** A text field knows one kind of line break. Text that had another kind keeps it. */
export function withLineBreaksOf(typed: string, before: string): string {
  return typed.replace(LINE_BREAK, lineBreaksIn(before)[0] ?? "\n");
}

/** The text a field starts with, as the field itself would give it back. */
export const fieldText = (cell: Cell): string => copyText(cell).text.replace(LINE_BREAK, "\n");

const asCell = (value: string | null): Cell =>
  value === null
    ? { t: "null" }
    : { t: "text", v: value, truncated: false, bytes: new TextEncoder().encode(value).length };

/** Edited cells of one result. They are kept here only, until they are proposed as a change. */
export class CellEdits {
  readonly #cells = new SvelteMap<string, EditedCell>();

  static #key(row: number, col: number): string {
    return `${row}:${col}`;
  }

  get count(): number {
    return this.#cells.size;
  }

  get rowCount(): number {
    return new Set([...this.#cells.values()].map((cell) => cell.row)).size;
  }

  at(row: number, col: number): EditedCell | undefined {
    return this.#cells.get(CellEdits.#key(row, col));
  }

  /** False when the database has this value already, so that there is no edit. */
  set(row: number, col: number, value: string | null, stored: Cell): boolean {
    const same = value === null ? stored.t === "null" : stored.t !== "null";
    if (same && (value === null || value === copyText(stored).text)) {
      this.undo(row, col);
      return false;
    }
    this.#cells.set(CellEdits.#key(row, col), { row, col, value });
    return true;
  }

  undo(row: number, col: number): void {
    this.#cells.delete(CellEdits.#key(row, col));
  }

  /** Lets go of these edits. A cell that was edited again since keeps its newer value. */
  drop(cells: readonly EditedCell[]): void {
    for (const cell of cells) {
      if (this.at(cell.row, cell.col) === cell) this.undo(cell.row, cell.col);
    }
  }

  clear(): void {
    this.#cells.clear();
  }

  /** In the order of the result. */
  list(): EditedCell[] {
    return [...this.#cells.values()].sort((a, b) => a.row - b.row || a.col - b.col);
  }

  /** The cell as it is drawn and copied. */
  shown(row: number, col: number, stored: Cell | undefined): Cell | undefined {
    const edited = this.at(row, col);
    return edited ? asCell(edited.value) : stored;
  }

  /** The rows with the edits in them. */
  over(source: RowSource): Pick<RowSource, "rowAt"> {
    return {
      rowAt: (index) =>
        source.rowAt(index)?.map((cell, col) => this.shown(index, col, cell) ?? cell),
    };
  }
}

/** Why rows cannot be deleted, or `null` when they can. */
export function whyNotDeleted({ rules, edits }: GridEditing): string | null {
  if (!rules) return CHECKING_EDITING;
  if (rules.kind === "readOnly") return rules.reason;
  if (rules.rows.kind === "refused") return rules.rows.reason;
  return edits.count > 0 ? EDITS_BEFORE_DELETING : null;
}

/** Why a cell cannot be edited, or `null` when it can. */
export function whyNot(
  rules: ResultEditing | null,
  col: number,
  stored: Cell | undefined,
): string | null {
  if (!rules) return CHECKING_EDITING;
  if (rules.kind === "readOnly") return rules.reason;
  const reason = rules.columns[col]?.readOnly;
  if (reason) return reason;
  if (!stored) return NOT_LOADED;
  if (stored.t === "bytes") return BINARY;
  if (stored.t === "unsupported") return NOT_SUPPORTED;
  const { text, incomplete } = copyText(stored);
  if (incomplete) return NOT_SHOWN_IN_FULL;
  return lineBreaksIn(text).length > 1 ? MIXED_LINE_BREAKS : null;
}
