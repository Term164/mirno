import type { ResultColumn } from "@mirno/contracts";
import { COPY_REFUSED, SELECT_CELLS_FIRST, copyAnnouncement, copyNotice } from "./announce";
import type { Announcer } from "./announcer.svelte";
import { selectionToTsv, type CellPosition, type SelectionBounds, type ViewRows } from "./model";
import type { RowSource } from "./rows.svelte";

export interface CopyInputs {
  readonly columns: readonly ResultColumn[];
  /** The rows as they are drawn, with the edits in them. */
  readonly shownRows: Pick<RowSource, "rowAt">;
  readonly view: ViewRows;
  readonly bounds: SelectionBounds | null;
}

export interface Copied {
  readonly text: string;
  readonly message: string;
  /** The same in a few words, shown next to the copy button. */
  readonly notice: string;
  /** Some values are cut or only described in the text. */
  readonly incomplete: boolean;
}

/** What can be copied out of a grid, always as it is shown: sorted, filtered and edited. */
export class GridClipboard {
  readonly #grid: CopyInputs;
  readonly #announcer: Announcer;

  constructor(grid: CopyInputs, announcer: Announcer) {
    this.#grid = grid;
    this.#announcer = announcer;
  }

  #copied(bounds: SelectionBounds, headers: boolean, spreadsheet: boolean): Copied {
    const { columns, shownRows, view } = this.#grid;
    const options = { headers, spreadsheet };
    const result = selectionToTsv(bounds, columns, shownRows, view, options);
    return {
      text: result.text,
      message: copyAnnouncement(result, options),
      notice: copyNotice(result),
      incomplete: result.incomplete,
    };
  }

  selection(headers: boolean, spreadsheet = false): Copied | null {
    const { bounds } = this.#grid;
    return bounds ? this.#copied(bounds, headers, spreadsheet) : null;
  }

  /** The one value of a cell, exactly as a selection of that cell alone would copy it. */
  cell({ row, col }: CellPosition): Copied {
    return this.#copied({ top: row, bottom: row, left: col, right: col }, false, false);
  }

  /** Every column of the row a cell is in. */
  row({ row }: CellPosition, headers: boolean): Copied {
    return this.#copied({ top: row, bottom: row, ...this.#allColumns() }, headers, false);
  }

  /** Every row and column. `null` when there is no row. */
  table(): Copied | null {
    const { count } = this.#grid.view;
    if (count === 0) return null;
    return this.#copied({ top: 0, bottom: count - 1, ...this.#allColumns() }, true, true);
  }

  #allColumns(): { left: number; right: number } {
    return { left: 0, right: Math.max(0, this.#grid.columns.length - 1) };
  }

  async write(copied: Copied | null): Promise<void> {
    if (!copied) {
      this.#announcer.tell(SELECT_CELLS_FIRST);
      return;
    }
    try {
      await navigator.clipboard.writeText(copied.text);
      this.#announcer.tell(copied.message, copied.notice);
    } catch {
      this.#announcer.tell(COPY_REFUSED);
    }
  }

  /** Answers the copy command of the system. */
  onCopy(event: ClipboardEvent): void {
    const copied = this.selection(false);
    if (!copied || !event.clipboardData) return;
    event.clipboardData.setData("text/plain", copied.text);
    event.preventDefault();
    this.#announcer.tell(copied.message, copied.notice);
  }
}
