import { assertNever, defaults, type Cell, type ResultColumn } from "@mirno/contracts";
import { untrack } from "svelte";
import {
  CANNOT_SORT,
  COPY_REFUSED,
  SELECT_CELLS_FIRST,
  copyAnnouncement,
  copyNotice,
  editAnnouncement,
  filterAnnouncement,
  resizeAnnouncement,
  selectedAllAnnouncement,
  sortAnnouncement,
} from "./announce";
import { trackPointer } from "../drag";
import { copyText } from "../format/cell";
import {
  fieldText,
  whyNot,
  whyNotDeleted,
  withLineBreaksOf,
  type GridEditing,
} from "./edits.svelte";
import { gridCommand, stopsPropagation, type GridCommand } from "./keys";
import {
  boundsOf,
  buildView,
  initialWidths,
  moveFocus,
  nextSort,
  sameOrder,
  selectionToTsv,
  viewRow,
  withWidth,
  isSelected,
  type CellPosition,
  type Selection,
  type SelectionBounds,
  type SortState,
} from "./model";
import type { RowSource } from "./rows.svelte";
import type { WholeTable } from "./whole";
import {
  columnAtOffset,
  columnStarts,
  columnWindow,
  itemAtOffset,
  itemTop,
  rowWindow,
  scrollLeftToReveal,
  scrollTopForIndex,
  scrollTopToReveal,
} from "./window";

export interface GridInputs {
  columns: readonly ResultColumn[];
  source: RowSource;
  rowHeight: number;
  /** Present when a person may edit cells here. */
  editing?: GridEditing | undefined;
  /** Present when the rows are a part of a table, and the database sorts and filters it. */
  whole?: WholeTable | undefined;
}

/** What the editor of one cell starts with. */
export interface OpenEditor {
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

interface Copied {
  text: string;
  message: string;
  /** The same in a few words, shown next to the copy button. */
  notice: string;
  /** Some values are cut or only described in the text. */
  incomplete: boolean;
}

/** The menu of a cell, with where on the screen it was asked for. */
export interface CellMenu {
  readonly x: number;
  readonly y: number;
  readonly at: CellPosition;
}

const { grid: settings } = defaults;

/**
 * Everything a result grid does with keys, pointer and scrolling: which cells are selected, how
 * rows are sorted and filtered, how wide columns are and what is copied. The component only draws.
 * `inputs` is read inside derived values, so the grid follows when columns, rows or density change.
 */
export class GridController {
  readonly #inputs: () => GridInputs;

  scroller = $state<HTMLDivElement>();
  gridElement = $state<HTMLDivElement>();
  scrollTop = $state(0);
  scrollLeft = $state(0);
  clientW = $state(800);
  clientH = $state(400);
  widths = $state<number[]>([]);
  /** How the loaded rows are sorted here. */
  sort = $state<SortState | null>(null);
  filterInput = $state("");
  filterApplied = $state("");
  filterColumn = $state<number | null>(null);
  /** The cells a person picked, with the order the rows had then. */
  #picked = $state.raw<{ selection: Selection; order: readonly number[] | null } | null>(null);
  inspecting = $state(false);
  editor = $state.raw<OpenEditor | null>(null);
  /** The cell the person tried to edit and could not. */
  #refused = $state.raw<CellPosition | null>(null);
  /** Why the rows the person wanted to delete stay. */
  #rowsRefused = $state<string | null>(null);
  announcement = $state("");
  /** What just happened, for people who see the screen. It goes again after a moment. */
  notice = $state("");
  menu = $state.raw<CellMenu | null>(null);
  #noticeTimer: ReturnType<typeof setTimeout> | undefined;

  #userSized = false;
  /** The order of the rows as they were last shown. */
  #order: readonly number[] | null = null;
  #filterTimer: ReturnType<typeof setTimeout> | undefined;

  constructor(inputs: () => GridInputs) {
    this.#inputs = inputs;
  }

  get columns(): readonly ResultColumn[] {
    return this.#inputs().columns;
  }

  get source(): RowSource {
    return this.#inputs().source;
  }

  get editing(): GridEditing | undefined {
    return this.#inputs().editing;
  }

  get whole(): WholeTable | undefined {
    return this.#inputs().whole;
  }

  get rowHeight(): number {
    return this.#inputs().rowHeight;
  }

  readonly gutter = settings.gutterPx;
  readonly defaultWidth = settings.defaultColumnPx;

  hasRows = $derived(this.source.loadedCount > 0);
  /** Whether any column says what type the database gives it. A computed column does not. */
  hasTypes = $derived(this.columns.some((column) => column.databaseType !== ""));
  headerH = $derived(
    this.rowHeight + settings.headerExtraPx + (this.hasTypes ? settings.headerTypePx : 0),
  );
  bodyH = $derived(Math.max(0, this.clientH - this.headerH));
  bodyW = $derived(Math.max(0, this.clientW - this.gutter));

  view = $derived.by(() => {
    const { source } = this;
    void source.revision;
    const { rowCount } = source;
    const { sort } = this;
    const filter =
      this.filterApplied.trim() === ""
        ? null
        : { text: this.filterApplied, col: this.filterColumn };
    // Sorts and filters what the person sees. An edit does not move its row away at once.
    return untrack(() => {
      const next = buildView({ rowCount, rowAt: this.#shownRows().rowAt }, sort, filter);
      // Rows that stand where they stood keep their order, and with it what is selected.
      if (sameOrder(this.#order, next.order)) return { ...next, order: this.#order };
      this.#order = next.order;
      return next;
    });
  });
  /**
   * What is selected. It is made of positions, so it ends when other rows come to stand there:
   * nothing a person did not pick can be copied or deleted.
   */
  selection = $derived.by((): Selection | null => {
    const picked = this.#picked;
    if (!picked || picked.order !== this.view.order) return null;
    const { anchor, focus } = picked.selection;
    return Math.max(anchor.row, focus.row) < this.view.count ? picked.selection : null;
  });
  rows = $derived(
    rowWindow({
      scrollTop: this.scrollTop,
      viewport: this.bodyH,
      itemSize: this.rowHeight,
      count: this.view.count,
      overscan: settings.overscanRows,
    }),
  );
  starts = $derived(columnStarts(this.widths));
  cols = $derived(columnWindow(this.starts, this.scrollLeft, this.bodyW, settings.overscanCols));
  bounds = $derived(this.selection ? boundsOf(this.selection) : null);
  focusCell = $derived(this.selection?.focus ?? null);
  /** Why that cell cannot be edited, or the rows not be deleted. */
  refusal = $derived(
    this.#refused && this.editing
      ? whyNot(this.editing.rules, this.#refused.col, this.cellAt(this.#refused).stored)
      : this.#rowsRefused,
  );
  /** The row of the open editor in the grid as it is sorted and filtered now. */
  editorRow = $derived.by(() => {
    if (!this.editor) return null;
    const { row } = this.editor;
    const at = this.view.order ? this.view.order.indexOf(row) : row;
    return at < 0 ? null : at;
  });

  /** How the rows are sorted, here or by the database. */
  shownSort = $derived.by((): SortState | null => {
    const { whole } = this;
    if (!whole) return this.sort;
    const { sort } = whole;
    const col = sort ? this.columns.findIndex((column) => column.name === sort.column) : -1;
    return sort && col >= 0 ? { col, direction: sort.direction } : null;
  });

  /** The filter field holds something else than what the database was asked for. */
  filterWaits = $derived(
    this.whole !== undefined && this.filterInput.trim() !== (this.whole.filter?.text ?? ""),
  );

  /** The number of a row of the grid, counted over the table when the grid holds a part of it. */
  rowNumber(row: number): number {
    return (this.whole?.offset ?? 0) + row + 1;
  }

  /** Effects the grid needs. Called once while the component is being set up. */
  install(): void {
    // A drag that is still going when the grid goes away stops listening.
    $effect(() => () => this.#stopDrag?.());

    $effect(() => {
      const element = this.scroller;
      if (!element) return;
      const measure = () => {
        const width = element.clientWidth;
        const height = element.clientHeight;
        // A grid that gets smaller, because the inspector opened below it or the window shrank,
        // keeps the cell the person is on in view. Its row and its column are looked at apart: a
        // row they had scrolled away from stays away, and so does a column.
        const shown = this.#focusInView();
        const keepRow = height < this.clientH && shown.row;
        const keepColumn = width < this.clientW && shown.column;
        this.clientW = width;
        this.clientH = height;
        const focus = this.selection?.focus;
        if (focus && (keepRow || keepColumn))
          this.#reveal(focus, { row: keepRow, column: keepColumn });
      };
      // It reads what it writes, and must run again only for another element.
      untrack(measure);
      const watcher = new ResizeObserver(measure);
      watcher.observe(element);
      return () => watcher.disconnect();
    });

    $effect(() => {
      const current = this.columns;
      void this.hasRows;
      if (this.#userSized && this.widths.length === current.length) return;
      untrack(() => {
        this.widths = initialWidths(current, this.source);
        this.#userSized = false;
      });
    });

    $effect(() => {
      // Positions mean something else once the columns change, so the view starts over.
      void this.columns;
      untrack(() => {
        this.sort = null;
        this.#picked = null;
        this.inspecting = false;
        this.editor = null;
        this.menu = null;
        this.#refused = null;
        this.#rowsRefused = null;
        this.#takeFilter();
        this.#userSized = false;
        // Other rows of a table are read from the top.
        if (this.whole && this.scroller) this.scroller.scrollTop = 0;
      });
    });

    $effect(() => {
      this.source.ensure?.(this.rows.first, this.rows.end);
    });

    $effect(() => {
      if (this.filterApplied.trim() !== "") this.#announceFilter();
    });

    $effect(() => () => clearTimeout(this.#filterTimer));
    $effect(() => () => clearTimeout(this.#noticeTimer));
  }

  /* ---------- filter ---------- */

  #announceFilter(): void {
    this.announcement = filterAnnouncement(
      this.filterApplied,
      this.view.count,
      this.source.loadedCount,
    );
  }

  /** A new result comes with the filter it was asked for, or without one. */
  #takeFilter(): void {
    const filter = this.whole?.filter ?? null;
    this.filterApplied = "";
    this.filterInput = filter?.text ?? "";
    this.filterColumn = filter?.column
      ? this.columns.findIndex((column) => column.name === filter.column)
      : null;
  }

  /** Asks the database for the rows that hold what is in the filter field. */
  search(): void {
    const { whole } = this;
    if (!whole) return;
    const text = this.filterInput.trim();
    const column =
      this.filterColumn === null ? null : (this.columns[this.filterColumn]?.name ?? null);
    const now = whole.filter;
    if (text === (now?.text ?? "") && (text === "" || column === now?.column)) return;
    whole.onFilter(text === "" ? null : { text, column });
  }

  onFilterColumn = (): void => {
    if (this.whole) this.search();
    else this.onFilterInput();
  };

  onFilterInput = (): void => {
    clearTimeout(this.#filterTimer);
    if (this.whole) {
      // Every key would be a query of the whole table, so only an emptied field asks at once.
      if (this.filterInput === "") this.search();
      return;
    }
    this.#filterTimer = setTimeout(() => {
      this.filterApplied = this.filterInput;
      this.#announceFilter();
    }, settings.filterDelayMs);
  };

  clearFilter(): void {
    this.filterInput = "";
    if (this.whole) {
      this.search();
      return;
    }
    this.filterApplied = "";
    this.announcement = filterAnnouncement("", 0, 0);
  }

  /* ---------- scrolling ---------- */

  onScroll = (event: Event): void => {
    const el = event.currentTarget as HTMLDivElement;
    this.scrollTop = el.scrollTop;
    this.scrollLeft = el.scrollLeft;
    this.#leaveHiddenEditor();
  };

  /** Typing must not go to a field nobody sees. Leaving the field keeps what was typed. */
  #leaveHiddenEditor(): void {
    if (this.editorRow === null) return;
    const top = itemTop(this.rows, this.editorRow, this.rowHeight);
    if (top + this.rowHeight <= 0 || top >= this.bodyH)
      this.gridElement?.focus({ preventScroll: true });
  }

  /** Whether all of the row, and all of the column, of the cell in use is shown at this size. */
  #focusInView(): { row: boolean; column: boolean } {
    const focus = this.selection?.focus;
    if (!focus) return { row: false, column: false };
    return {
      row: this.#topToReveal(focus.row) === null,
      column: scrollLeftToReveal(focus.col, this.starts, this.scrollLeft, this.bodyW) === null,
    };
  }

  #topToReveal(row: number): number | null {
    return scrollTopToReveal(row, {
      scrollTop: this.scrollTop,
      viewport: this.bodyH,
      itemSize: this.rowHeight,
      count: this.view.count,
    });
  }

  #reveal(position: CellPosition, axes = { row: true, column: true }): void {
    const { scroller } = this;
    if (!scroller) return;
    const top = axes.row ? this.#topToReveal(position.row) : null;
    const left = axes.column
      ? scrollLeftToReveal(position.col, this.starts, this.scrollLeft, this.bodyW)
      : null;
    if (top !== null) scroller.scrollTop = top;
    if (left !== null) scroller.scrollLeft = left;
    if (top !== null) this.scrollTop = scroller.scrollTop;
    if (left !== null) this.scrollLeft = scroller.scrollLeft;
  }

  /* ---------- selection ---------- */

  #select(anchor: CellPosition, focus: CellPosition): void {
    this.#picked = { selection: { anchor, focus }, order: this.view.order };
    this.#refused = null;
    this.#rowsRefused = null;
  }

  #lastCol(): number {
    return Math.max(0, this.columns.length - 1);
  }

  #pageRows(): number {
    return Math.max(1, Math.floor(this.bodyH / this.rowHeight) - 1);
  }

  /* ---------- sort and width ---------- */

  applySort(col: number, direction?: "asc" | "desc"): void {
    const { whole } = this;
    if (whole) {
      const column = this.columns[col]?.name;
      const next = direction ? { col, direction } : nextSort(this.shownSort, col);
      if (column === undefined || !whole.columns.includes(column)) {
        this.announcement = CANNOT_SORT;
        return;
      }
      whole.onSort(next && { column, direction: next.direction });
      return;
    }
    this.sort = direction ? { col, direction } : nextSort(this.sort, col);
    this.#picked = null;
    if (this.scroller) this.scroller.scrollTop = 0;
    this.announcement = sortAnnouncement(this.sort, this.columns[col]?.name ?? "column");
  }

  clearSort(): void {
    if (this.whole) {
      if (this.shownSort) this.whole.onSort(null);
      return;
    }
    this.sort = null;
    this.announcement = "Sort cleared.";
  }

  resizeColumn(col: number, width: number): void {
    this.widths = withWidth(this.widths, col, width);
    this.#userSized = true;
  }

  fitColumn(col: number): void {
    const column = this.columns[col];
    if (!column) return;
    const fitted = initialWidths([column], this.source, settings.fitSampleRows)[0];
    if (fitted !== undefined) this.resizeColumn(col, fitted);
  }

  #stopDrag: (() => void) | null = null;

  startResize(event: PointerEvent, col: number): void {
    event.preventDefault();
    event.stopPropagation();
    const startX = event.clientX;
    const startWidth = this.widths[col] ?? this.defaultWidth;
    trackPointer(event, {
      onMove: (e) => this.resizeColumn(col, startWidth + e.clientX - startX),
    });
  }

  /* ---------- copy ---------- */

  #copy(bounds: SelectionBounds, withHeaders: boolean, spreadsheet: boolean): Copied {
    const result = selectionToTsv(bounds, this.columns, this.#shownRows(), this.view, {
      headers: withHeaders,
      spreadsheet,
    });
    return {
      text: result.text,
      message: copyAnnouncement(result, { headers: withHeaders, spreadsheet }),
      notice: copyNotice(result),
      incomplete: result.incomplete,
    };
  }

  copySelection(withHeaders: boolean, spreadsheet = false): Copied | null {
    const { bounds } = this;
    return bounds ? this.#copy(bounds, withHeaders, spreadsheet) : null;
  }

  /** The one value of a cell, exactly as a selection of that cell alone would copy it. */
  copyCell(at: CellPosition): Copied {
    return this.#copy({ top: at.row, bottom: at.row, left: at.col, right: at.col }, false, false);
  }

  /** Every column of the row a cell is in. */
  copyRow(at: CellPosition, withHeaders: boolean): Copied {
    const bounds = { top: at.row, bottom: at.row, left: 0, right: this.#lastCol() };
    return this.#copy(bounds, withHeaders, false);
  }

  /** Every row and column as they are shown: sorted, filtered and with the edits in them. */
  copyTable(): Copied | null {
    if (this.view.count === 0) return null;
    const bounds = { top: 0, bottom: this.view.count - 1, left: 0, right: this.#lastCol() };
    return this.#copy(bounds, true, true);
  }

  /** Says something to everyone: read out, and shown for a moment. */
  tell(message: string, notice: string): void {
    this.announcement = message;
    this.notice = notice;
    clearTimeout(this.#noticeTimer);
    this.#noticeTimer = setTimeout(() => (this.notice = ""), settings.noticeMs);
  }

  async writeClipboard(copied: Copied | null): Promise<void> {
    if (!copied) {
      this.tell(SELECT_CELLS_FIRST, SELECT_CELLS_FIRST);
      return;
    }
    try {
      await navigator.clipboard.writeText(copied.text);
      this.tell(copied.message, copied.notice);
    } catch {
      this.tell(COPY_REFUSED, COPY_REFUSED);
    }
  }

  /** A field inside the grid has its own keys and copies its own text. */
  #isField(target: EventTarget | null): boolean {
    return (
      target instanceof HTMLInputElement ||
      target instanceof HTMLSelectElement ||
      target instanceof HTMLTextAreaElement
    );
  }

  onCopy = (event: ClipboardEvent): void => {
    if (this.#isField(event.target)) return;
    const copied = this.copySelection(false);
    if (!copied || !event.clipboardData) return;
    event.clipboardData.setData("text/plain", copied.text);
    event.preventDefault();
    this.tell(copied.message, copied.notice);
  };

  /* ---------- keyboard ---------- */

  onKeyDown = (event: KeyboardEvent): void => {
    if (this.#isField(event.target)) return;
    if (event.target instanceof HTMLButtonElement && event.target.closest("[data-grid-ignore]"))
      return;
    if (this.view.count === 0) return;
    const command = gridCommand(event, {
      inspecting: this.inspecting,
      editing: this.editing !== undefined,
      resizeStep: settings.resizeStepPx,
      resizeStepLarge: settings.resizeStepLargePx,
    });
    if (!command) return;
    event.preventDefault();
    if (stopsPropagation(command)) event.stopPropagation();
    this.#run(command);
  };

  #run(command: GridCommand): void {
    const current = this.selection?.focus ?? { row: 0, col: 0 };
    switch (command.kind) {
      case "sort":
        this.applySort(current.col, command.direction);
        break;
      case "resize": {
        this.resizeColumn(
          current.col,
          (this.widths[current.col] ?? this.defaultWidth) + command.step,
        );
        this.announcement = resizeAnnouncement(
          this.columns[current.col]?.name ?? "Column",
          this.widths[current.col] ?? this.defaultWidth,
        );
        break;
      }
      case "clearSort":
        this.clearSort();
        break;
      case "selectAll":
        this.#select({ row: 0, col: 0 }, { row: this.view.count - 1, col: this.#lastCol() });
        this.announcement = selectedAllAnnouncement(this.view.count);
        break;
      case "copy":
        void this.writeClipboard(this.copySelection(true, command.spreadsheet));
        break;
      case "selectRow":
        this.#select({ row: current.row, col: 0 }, { row: current.row, col: this.#lastCol() });
        break;
      case "selectColumn":
        this.#select({ row: 0, col: current.col }, { row: this.view.count - 1, col: current.col });
        break;
      case "inspect":
        if (!this.selection) this.#select(current, current);
        this.inspecting = !this.inspecting;
        break;
      case "edit":
        if (!this.selection) this.#select(current, current);
        this.edit(current);
        break;
      case "menu":
        if (!this.selection) this.#select(current, current);
        this.openMenuAtFocus();
        break;
      case "closeInspect":
        this.inspecting = false;
        break;
      case "move":
        this.#move(current, command);
        break;
      default:
        assertNever(command, "grid command");
    }
  }

  #move(current: CellPosition, command: Extract<GridCommand, { kind: "move" }>): void {
    const target = moveFocus(current, command.key, {
      rows: this.view.count,
      cols: this.columns.length,
      pageRows: this.#pageRows(),
      jump: command.jump,
    });
    if (command.extend && this.selection) this.#select(this.selection.anchor, target);
    else this.#select(target, target);
    // Jumps land the row at the top so the destination is easy to find.
    const jumped = (command.key === "Home" || command.key === "End") && command.jump;
    if (jumped && this.scroller) {
      this.scroller.scrollTop = scrollTopForIndex(target.row, {
        viewport: this.bodyH,
        itemSize: this.rowHeight,
        count: this.view.count,
      });
      this.scrollTop = this.scroller.scrollTop;
    }
    this.#reveal(target);
  }

  onFocusGrid = (event: FocusEvent): void => {
    if (event.target !== this.gridElement) return;
    if (!this.selection && this.view.count > 0)
      this.#select({ row: 0, col: 0 }, { row: 0, col: 0 });
  };

  closeInspector(): void {
    this.inspecting = false;
    this.gridElement?.focus({ preventScroll: true });
  }

  /* ---------- editing ---------- */

  /** The rows as they are drawn, with the edits in them. */
  #shownRows(): Pick<RowSource, "rowAt"> {
    const { source, editing } = this;
    return editing?.edits.over(source) ?? { rowAt: (index) => source.rowAt(index) };
  }

  #stored(row: number, col: number): Cell | undefined {
    return this.source.rowAt(row)?.[col];
  }

  /** The value of a cell in the grid, as edited or else as the database has it. */
  cellAt(at: CellPosition): { cell: Cell | undefined; edited: boolean; stored: Cell | undefined } {
    const row = viewRow(this.view, at.row);
    const stored = this.#stored(row, at.col);
    const edits = this.editing?.edits;
    const edited = edits?.at(row, at.col) !== undefined;
    return { cell: edits ? edits.shown(row, at.col, stored) : stored, edited, stored };
  }

  /** What a cell of the column can be set to, when that is a list and the cell can be edited. */
  choicesOf(col: number): readonly string[] {
    const rules = this.editing?.rules;
    const column = rules?.kind === "editable" ? rules.columns[col] : undefined;
    return column && column.readOnly === null ? column.choices : [];
  }

  /** Opens the editor of a cell, or says why it cannot be edited. */
  edit(at: CellPosition): void {
    const { editing } = this;
    if (!editing) return;
    const { cell, edited, stored } = this.cellAt(at);
    this.#refused = at;
    if (this.refusal !== null) this.announcement = this.refusal;
    if (this.refusal !== null || !cell || editing.rules?.kind !== "editable") return;
    this.#refused = null;
    const row = viewRow(this.view, at.row);
    // The first click of a double click can open it already. Opening it twice would lose the text.
    if (this.editor?.row === row && this.editor.col === at.col) return;
    this.#reveal(at);
    const type = this.columns[at.col]?.type;
    this.editor = {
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

  /** How many rows are selected, whichever of their cells are. */
  selectedRows = $derived(this.bounds ? this.bounds.bottom - this.bounds.top + 1 : 0);

  /** Asks for the deletion of the selected rows, or says why they stay. */
  deleteRows(): void {
    const { editing, bounds } = this;
    if (!editing?.onDelete || !bounds) return;
    this.#refused = null;
    this.#rowsRefused = whyNotDeleted(editing);
    if (this.#rowsRefused !== null) {
      this.announcement = this.#rowsRefused;
      return;
    }
    const rows = Array.from({ length: this.selectedRows }, (_, at) =>
      viewRow(this.view, bounds.top + at),
    );
    editing.onDelete(rows);
  }

  /** Sets a cell to a value as the field gives it, NULL is `null`, and says what came of it. */
  #setCell(row: number, col: number, value: string | null): void {
    const stored = this.#stored(row, col);
    if (!this.editing || !stored) return;
    const text = value === null ? null : withLineBreaksOf(value, copyText(stored).text);
    const edited = this.editing.edits.set(row, col, text, stored);
    this.announcement = editAnnouncement(this.columns[col]?.name ?? "Column", row + 1, edited);
  }

  /** Keeps the value of the open editor in the window and closes it. */
  keepEdit(value: string | null, returnFocus: boolean): void {
    const { editor } = this;
    if (!editor || !this.editing) return;
    this.#setCell(editor.row, editor.col, value);
    this.closeEditor(returnFocus);
  }

  undoEdit(): void {
    const { editor, editing } = this;
    if (!editor || !editing) return;
    editing.edits.undo(editor.row, editor.col);
    const name = this.columns[editor.col]?.name ?? "Column";
    this.announcement = editAnnouncement(name, editor.row + 1, false);
    this.closeEditor(true);
  }

  closeEditor(returnFocus: boolean): void {
    this.editor = null;
    if (returnFocus) this.gridElement?.focus({ preventScroll: true });
  }

  /* ---------- pointer ---------- */

  onBodyDoubleClick = (event: MouseEvent): void => {
    if (!(event.target instanceof Element)) return;
    const cell = event.target.closest<HTMLElement>("[data-cell]");
    if (cell) this.edit({ row: Number(cell.dataset["r"]), col: Number(cell.dataset["c"]) });
  };

  /** The arrow of a cell with a list of values. */
  onBodyClick = (event: MouseEvent): void => {
    if (!(event.target instanceof Element) || !event.target.closest("[data-choose]")) return;
    if (this.focusCell) this.edit(this.focusCell);
  };

  #hitTest(clientX: number, clientY: number): CellPosition | null {
    const { scroller } = this;
    if (!scroller || this.view.count === 0) return null;
    const rect = scroller.getBoundingClientRect();
    const x = clientX - rect.left - this.gutter + this.scrollLeft;
    const y = clientY - rect.top - this.headerH;
    const row = itemAtOffset(Math.max(0, Math.min(y, this.bodyH - 1)), {
      scrollTop: this.scrollTop,
      viewport: this.bodyH,
      itemSize: this.rowHeight,
      count: this.view.count,
    });
    const col = columnAtOffset(
      this.starts,
      Math.max(0, Math.min(x, (this.starts[this.columns.length] ?? 1) - 1)),
    );
    if (row === null || col === null) return null;
    return { row, col };
  }

  #pointerDownCell(event: PointerEvent, row: number, col: number): void {
    if (event.button !== 0) return;
    this.gridElement?.focus({ preventScroll: true });
    const target = { row, col };
    if (event.shiftKey && this.selection) this.#select(this.selection.anchor, target);
    else this.#select(target, target);
    this.#stopDrag?.();
    this.#stopDrag = trackPointer(event, {
      scope: "window",
      onMove: (e) => {
        const hit = this.#hitTest(e.clientX, e.clientY);
        if (hit && this.selection) {
          this.#select(this.selection.anchor, hit);
          this.#reveal(hit);
        }
      },
      onEnd: () => (this.#stopDrag = null),
    });
  }

  #pointerDownRowHeader(event: PointerEvent, row: number): void {
    if (event.button !== 0) return;
    this.gridElement?.focus({ preventScroll: true });
    const full = { row, col: this.#lastCol() };
    if (event.shiftKey && this.selection) this.#select(this.selection.anchor, full);
    else this.#select({ row, col: 0 }, full);
  }

  /**
   * Opens the menu of the cell under the pointer. A cell outside the selection becomes the
   * selection first, so the menu never acts on something other than what was pointed at.
   */
  onBodyContextMenu = (event: MouseEvent): void => {
    if (!(event.target instanceof Element)) return;
    if (this.#isField(event.target)) return;
    const cell = event.target.closest<HTMLElement>("[data-cell]");
    if (!cell) return;
    event.preventDefault();
    const at = { row: Number(cell.dataset["r"]), col: Number(cell.dataset["c"]) };
    if (!isSelected(this.bounds, at.row, at.col)) this.#select(at, at);
    this.menu = { x: event.clientX, y: event.clientY, at };
  };

  /** The same menu from the keyboard, for the cell in focus. */
  openMenuAtFocus(): void {
    const at = this.focusCell;
    const element = at
      ? this.gridElement?.querySelector<HTMLElement>(
          `[data-cell][data-r="${at.row}"][data-c="${at.col}"]`,
        )
      : null;
    if (!at || !element) return;
    const rect = element.getBoundingClientRect();
    this.menu = { x: rect.left + 8, y: rect.bottom, at };
  }

  closeMenu(): void {
    this.menu = null;
    this.gridElement?.focus({ preventScroll: true });
  }

  inspect(at: CellPosition): void {
    if (!isSelected(this.bounds, at.row, at.col)) this.#select(at, at);
    this.inspecting = true;
  }

  /** One listener on the body finds the cell or row header under the pointer. */
  onBodyPointerDown = (event: PointerEvent): void => {
    if (!(event.target instanceof Element)) return;
    const cell = event.target.closest<HTMLElement>("[data-cell]");
    if (cell) {
      this.#pointerDownCell(event, Number(cell.dataset["r"]), Number(cell.dataset["c"]));
      return;
    }
    const header = event.target.closest<HTMLElement>("[data-rowhead]");
    if (header) this.#pointerDownRowHeader(event, Number(header.dataset["r"]));
  };
}
