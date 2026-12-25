import type { Cell, ResultColumn } from "@mirno/contracts";
import { copyText } from "../format/cell";
import { editAnnouncement } from "./announce";
import type { Announcer } from "./announcer.svelte";
import {
  fieldText,
  whyNot,
  whyNotDeleted,
  withLineBreaksOf,
  type GridEditing,
} from "./edits.svelte";
import { viewRow, type CellPosition, type SelectionBounds, type ViewRows } from "./model";
import type { RowSource } from "./rows.svelte";
import type { GridViewport } from "./viewport.svelte";

/** What the editor of one cell starts with. */
export interface OpenCell {
  /** Counted over the whole result, however it is sorted and filtered. */
  readonly row: number;
  readonly col: number;
  readonly text: string;
  readonly isNull: boolean;
  readonly canBeNull: boolean;
  readonly isText: boolean;
  readonly edited: boolean;
  /** The only values the column takes besides NULL. Empty when any can be typed. */
  readonly choices: readonly string[];
}

/** One cell as it is drawn. */
export interface ShownCell {
  readonly cell: Cell | undefined;
  readonly edited: boolean;
  /** What the database has. */
  readonly stored: Cell | undefined;
}

export interface EditorInputs {
  readonly columns: readonly ResultColumn[];
  readonly source: RowSource;
  /** Present when a person may edit cells here. */
  readonly editing: GridEditing | undefined;
  readonly view: ViewRows;
  readonly bounds: SelectionBounds | null;
  focusGrid(): void;
}

/** Editing cells and deleting rows, or the reason why neither is possible. Nothing is saved here. */
export class GridEditor {
  readonly #grid: EditorInputs;
  readonly #viewport: GridViewport;
  readonly #announcer: Announcer;

  open = $state.raw<OpenCell | null>(null);
  /** The cell the person tried to edit and could not. */
  #refused = $state.raw<CellPosition | null>(null);
  /** Why the rows the person wanted to delete stay. */
  #rowsRefused = $state<string | null>(null);

  constructor(grid: EditorInputs, viewport: GridViewport, announcer: Announcer) {
    this.#grid = grid;
    this.#viewport = viewport;
    this.#announcer = announcer;
  }

  /** Why that cell cannot be edited, or the rows not be deleted. */
  refusal = $derived.by(() => {
    const { editing } = this.#grid;
    return this.#refused && editing
      ? whyNot(editing.rules, this.#refused.col, this.cellAt(this.#refused).stored)
      : this.#rowsRefused;
  });

  /** The row of the open editor in the grid as it is sorted and filtered now. */
  openRow = $derived.by(() => {
    if (!this.open) return null;
    const { row } = this.open;
    const { order } = this.#grid.view;
    const at = order ? order.indexOf(row) : row;
    return at < 0 ? null : at;
  });

  /** How many rows are selected, whichever of their cells are. */
  selectedRows = $derived.by(() => {
    const { bounds } = this.#grid;
    return bounds ? bounds.bottom - bounds.top + 1 : 0;
  });

  #stored(row: number, col: number): Cell | undefined {
    return this.#grid.source.rowAt(row)?.[col];
  }

  #nameOf(col: number): string {
    return this.#grid.columns[col]?.name ?? "Column";
  }

  /** The value of a cell in the grid, as edited or else as the database has it. */
  cellAt(at: CellPosition): ShownCell {
    const row = viewRow(this.#grid.view, at.row);
    const stored = this.#stored(row, at.col);
    const edits = this.#grid.editing?.edits;
    const edited = edits?.at(row, at.col) !== undefined;
    return { cell: edits ? edits.shown(row, at.col, stored) : stored, edited, stored };
  }

  /** A cell that is known to be read-only. Until the service answered, nothing is said. */
  isLocked(col: number): boolean {
    const rules = this.#grid.editing?.rules;
    if (!rules) return false;
    return rules.kind === "readOnly" || rules.columns[col]?.readOnly !== null;
  }

  /** What a cell of the column can be set to, when that is a list and the cell can be edited. */
  choicesOf(col: number): readonly string[] {
    const rules = this.#grid.editing?.rules;
    const column = rules?.kind === "editable" ? rules.columns[col] : undefined;
    return column && column.readOnly === null ? column.choices : [];
  }

  /** Opens the editor of a cell, or says why it cannot be edited. */
  edit(at: CellPosition): void {
    const { editing, columns, view } = this.#grid;
    if (!editing) return;
    const { cell, edited, stored } = this.cellAt(at);
    const refusal = whyNot(editing.rules, at.col, stored);
    this.#refused = refusal === null ? null : at;
    if (refusal !== null) this.#announcer.say(refusal);
    if (refusal !== null || !cell || editing.rules?.kind !== "editable") return;
    const row = viewRow(view, at.row);
    // The first click of a double click can open it already. Opening it twice would lose the text.
    if (this.open?.row === row && this.open.col === at.col) return;
    this.#viewport.reveal(at);
    const type = columns[at.col]?.type;
    this.open = {
      row,
      col: at.col,
      text: fieldText(cell),
      isNull: cell.t === "null",
      canBeNull: editing.rules.columns[at.col]?.nullable ?? false,
      isText: type === "text" || type === "unknown",
      edited,
      choices: this.choicesOf(at.col),
    };
  }

  /** Keeps the value of the open editor in the window and closes it. NULL is `null`. */
  keep(value: string | null, returnFocus: boolean): void {
    const { open } = this;
    const { editing } = this.#grid;
    if (!open || !editing) return;
    const stored = this.#stored(open.row, open.col);
    if (stored) {
      const text = value === null ? null : withLineBreaksOf(value, copyText(stored).text);
      this.#say(open, editing.edits.set(open.row, open.col, text, stored));
    }
    this.close(returnFocus);
  }

  undo(): void {
    const { open } = this;
    const { editing } = this.#grid;
    if (!open || !editing) return;
    editing.edits.undo(open.row, open.col);
    this.#say(open, false);
    this.close(true);
  }

  #say({ row, col }: CellPosition, edited: boolean): void {
    this.#announcer.say(editAnnouncement(this.#nameOf(col), row + 1, edited));
  }

  close(returnFocus: boolean): void {
    this.open = null;
    if (returnFocus) this.#grid.focusGrid();
  }

  /** Typing must not go to a field nobody sees. Leaving the field keeps what was typed. */
  leaveWhenHidden(): void {
    if (this.openRow !== null && !this.#viewport.isRowShown(this.openRow)) this.#grid.focusGrid();
  }

  /** Asks for the deletion of the selected rows, or says why they stay. */
  deleteRows(): void {
    const { editing, bounds, view } = this.#grid;
    if (!editing?.onDelete || !bounds) return;
    this.#refused = null;
    this.#rowsRefused = whyNotDeleted(editing);
    if (this.#rowsRefused !== null) {
      this.#announcer.say(this.#rowsRefused);
      return;
    }
    const rows = Array.from({ length: this.selectedRows }, (_, at) =>
      viewRow(view, bounds.top + at),
    );
    editing.onDelete(rows);
  }

  forgetRefusal(): void {
    this.#refused = null;
    this.#rowsRefused = null;
  }

  reset(): void {
    this.open = null;
    this.forgetRefusal();
  }
}
