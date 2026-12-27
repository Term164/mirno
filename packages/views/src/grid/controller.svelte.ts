import { assertNever, defaults, type ResultColumn } from "@mirno/contracts";
import { untrack } from "svelte";
import { filterAnnouncement, resizeAnnouncement, selectedAllAnnouncement } from "./announce";
import { Announcer } from "./announcer.svelte";
import { LoadedRows, PartOfTable, type Arrangement } from "./arrangement.svelte";
import { GridClipboard, type CopyInputs } from "./clipboard";
import { trackPointer } from "../drag";
import type { GridEditing } from "./edits.svelte";
import { GridEditor, type EditorInputs } from "./editor.svelte";
import { gridCommand, stopsPropagation, type GridAbilities, type GridCommand } from "./keys";
import {
  boundsOf,
  buildView,
  isSelected,
  moveFocus,
  sameOrder,
  viewRow,
  type CellPosition,
  type Selection,
} from "./model";
import type { RowSource } from "./rows.svelte";
import { GridViewport, type ViewportInputs } from "./viewport.svelte";
import type { WholeTable } from "./whole";

/** What the component was given. Each is read when it is needed, so the grid follows it alone. */
export interface GridInputs {
  readonly columns: readonly ResultColumn[];
  readonly source: RowSource;
  readonly rowHeight: number;
  /** Present when a person may edit cells here. */
  readonly editing: GridEditing | undefined;
  /** Present when the rows are a part of a table, and the database sorts and filters it. */
  readonly whole: WholeTable | undefined;
  /** Shows a row, counted from zero over the whole result, with the rows it is connected to. */
  readonly onFollow: ((row: number) => void) | undefined;
}

/** The menu of a cell, with where on the screen it was asked for. */
export interface CellMenu {
  readonly x: number;
  readonly y: number;
  readonly at: CellPosition;
}

const { grid: settings } = defaults;

/** A field inside the grid has its own keys and copies its own text. */
const isField = (target: EventTarget | null): boolean =>
  target instanceof HTMLInputElement ||
  target instanceof HTMLSelectElement ||
  target instanceof HTMLTextAreaElement;

/** The cell that was pressed or pointed at, by what its element says of itself. */
function cellOf(target: EventTarget | null, selector = "[data-cell]"): CellPosition | null {
  const element = target instanceof Element ? target.closest<HTMLElement>(selector) : null;
  if (!element) return null;
  return { row: Number(element.dataset["r"]), col: Number(element.dataset["c"] ?? 0) };
}

/**
 * What a result grid does with keys and pointer, and which cells are selected. Its parts do the
 * rest: `arranged` sorts and filters, `viewport` scrolls and sizes, `clipboard` copies, `editor`
 * edits and `announcer` says what happened. The components only draw.
 */
export class GridController implements ViewportInputs, CopyInputs, EditorInputs {
  readonly #inputs: GridInputs;
  readonly #loaded: LoadedRows;
  readonly #part: PartOfTable;
  readonly announcer = new Announcer();
  readonly viewport: GridViewport;
  readonly clipboard: GridClipboard;
  readonly editor: GridEditor;

  gridElement = $state<HTMLDivElement>();
  /** The cells a person picked, with the order the rows had then. */
  #picked = $state.raw<{ selection: Selection; order: readonly number[] | null } | null>(null);
  inspecting = $state(false);
  menu = $state.raw<CellMenu | null>(null);
  /** The order of the rows as they were last shown. */
  #order: readonly number[] | null = null;
  #stopDrag: (() => void) | null = null;

  constructor(inputs: GridInputs) {
    this.#inputs = inputs;
    const columns = () => inputs.columns;
    this.#loaded = new LoadedRows(columns, this.announcer);
    this.#part = new PartOfTable(() => inputs.whole, columns, this.announcer);
    this.viewport = new GridViewport(this);
    this.clipboard = new GridClipboard(this, this.announcer);
    this.editor = new GridEditor(this, this.viewport, this.announcer);
  }

  get columns(): readonly ResultColumn[] {
    return this.#inputs.columns;
  }

  get source(): RowSource {
    return this.#inputs.source;
  }

  get editing(): GridEditing | undefined {
    return this.#inputs.editing;
  }

  get canFollow(): boolean {
    return this.#inputs.onFollow !== undefined;
  }

  get abilities(): GridAbilities {
    return { editing: this.editing !== undefined, following: this.canFollow };
  }

  get rowHeight(): number {
    return this.#inputs.rowHeight;
  }

  arranged = $derived.by((): Arrangement => (this.#inputs.whole ? this.#part : this.#loaded));

  view = $derived.by(() => {
    const { source } = this;
    void source.revision;
    const { rowCount } = source;
    const { sort, filter } = this.arranged.here;
    // Sorts and filters what the person sees. An edit does not move its row away at once.
    return untrack(() => {
      const next = buildView({ rowCount, rowAt: this.shownRows.rowAt }, sort, filter);
      // Rows that stand where they stood keep their order, and with it what is selected.
      if (sameOrder(this.#order, next.order)) return { ...next, order: this.#order };
      this.#order = next.order;
      return next;
    });
  });

  get count(): number {
    return this.view.count;
  }

  /** The rows as they are drawn, with the edits in them. */
  get shownRows(): Pick<RowSource, "rowAt"> {
    const { source, editing } = this;
    return editing?.edits.over(source) ?? { rowAt: (index) => source.rowAt(index) };
  }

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
  bounds = $derived(this.selection ? boundsOf(this.selection) : null);
  /** The cell the person is on. */
  focus = $derived(this.selection?.focus ?? null);

  isFocus(row: number, col: number): boolean {
    return this.focus?.row === row && this.focus.col === col;
  }

  /** The number of a row of the grid, counted over the table when the grid holds a part of it. */
  rowNumber(row: number): number {
    return this.arranged.offset + row + 1;
  }

  /** Effects the grid needs. Called once while the component is being set up. */
  install(): void {
    this.viewport.install();

    $effect(() => {
      // Positions mean something else once the columns change, so the view starts over.
      void this.columns;
      const { arranged } = this;
      untrack(() => {
        this.#picked = null;
        this.inspecting = false;
        this.menu = null;
        this.editor.reset();
        arranged.reset();
        this.viewport.forgetWidths();
        // Other rows of a table are read from the top.
        if (arranged === this.#part) this.viewport.toTop();
      });
    });

    $effect(() => {
      const { filter } = this.arranged.here;
      if (filter)
        this.announcer.say(
          filterAnnouncement(filter.text, this.view.count, this.source.loadedCount),
        );
    });

    // What is still going when the grid goes away ends.
    $effect(() => () => {
      this.#stopDrag?.();
      this.#loaded.stop();
      this.announcer.stop();
    });
  }

  onScroll = (event: Event): void => {
    this.viewport.scrolled(event.currentTarget as HTMLDivElement);
    this.editor.leaveWhenHidden();
  };

  focusGrid(): void {
    this.gridElement?.focus({ preventScroll: true });
  }

  /* ---------- selection ---------- */

  #select(anchor: CellPosition, focus: CellPosition): void {
    this.#picked = { selection: { anchor, focus }, order: this.view.order };
    this.editor.forgetRefusal();
  }

  /** Selects from where the selection began, or starts a new one. */
  #extendTo(target: CellPosition, extend: boolean, start = target): void {
    this.#select(extend && this.selection ? this.selection.anchor : start, target);
  }

  #selectUnlessSelected(at: CellPosition): void {
    if (!isSelected(this.bounds, at.row, at.col)) this.#select(at, at);
  }

  #lastCol(): number {
    return Math.max(0, this.columns.length - 1);
  }

  sortBy(col: number, direction?: "asc" | "desc"): void {
    const { order } = this.view;
    this.arranged.sortBy(col, direction);
    // The grid sorted these rows itself, so other ones are at the top now.
    if (this.view.order !== order) this.viewport.toTop();
  }

  /* ---------- keyboard ---------- */

  onCopy = (event: ClipboardEvent): void => {
    if (!isField(event.target)) this.clipboard.onCopy(event);
  };

  onKeyDown = (event: KeyboardEvent): void => {
    if (isField(event.target)) return;
    if (event.target instanceof HTMLButtonElement && event.target.closest("[data-grid-ignore]"))
      return;
    if (this.view.count === 0) return;
    const command = gridCommand(event, {
      inspecting: this.inspecting,
      ...this.abilities,
      resizeStep: settings.resizeStepPx,
      resizeStepLarge: settings.resizeStepLargePx,
    });
    if (!command) return;
    event.preventDefault();
    if (stopsPropagation(command)) event.stopPropagation();
    this.#run(command);
  };

  #run(command: GridCommand): void {
    const current = this.focus ?? { row: 0, col: 0 };
    const lastRow = this.view.count - 1;
    switch (command.kind) {
      case "sort":
        this.sortBy(current.col, command.direction);
        break;
      case "resize":
        this.viewport.resize(current.col, this.viewport.widthOf(current.col) + command.step);
        this.announcer.say(
          resizeAnnouncement(
            this.columns[current.col]?.name ?? "Column",
            this.viewport.widthOf(current.col),
          ),
        );
        break;
      case "clearSort":
        this.arranged.clearSort();
        break;
      case "selectAll":
        this.#select({ row: 0, col: 0 }, { row: lastRow, col: this.#lastCol() });
        this.announcer.say(selectedAllAnnouncement(this.view.count));
        break;
      case "copy":
        void this.clipboard.write(this.clipboard.selection(true, command.spreadsheet));
        break;
      case "selectRow":
        this.#select({ row: current.row, col: 0 }, { row: current.row, col: this.#lastCol() });
        break;
      case "selectColumn":
        this.#select({ row: 0, col: current.col }, { row: lastRow, col: current.col });
        break;
      case "inspect":
        if (!this.selection) this.#select(current, current);
        this.inspecting = !this.inspecting;
        break;
      case "edit":
        if (!this.selection) this.#select(current, current);
        this.editor.edit(current);
        break;
      case "follow":
        this.follow(current.row);
        break;
      case "menu":
        if (!this.selection) this.#select(current, current);
        this.#openMenuAtFocus();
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
      pageRows: this.viewport.pageRows,
      jump: command.jump,
    });
    this.#extendTo(target, command.extend);
    if ((command.key === "Home" || command.key === "End") && command.jump)
      this.viewport.jumpTo(target.row);
    this.viewport.reveal(target);
  }

  onFocusGrid = (event: FocusEvent): void => {
    if (event.target !== this.gridElement) return;
    if (!this.selection && this.view.count > 0)
      this.#select({ row: 0, col: 0 }, { row: 0, col: 0 });
  };

  /* ---------- pointer ---------- */

  /** One listener on the body finds the cell or row header under the pointer. */
  onBodyPointerDown = (event: PointerEvent): void => {
    if (event.button !== 0) return;
    const cell = cellOf(event.target);
    const header = cell ? null : cellOf(event.target, "[data-rowhead]");
    if (cell) this.#pressCell(event, cell);
    if (header) {
      this.focusGrid();
      this.#extendTo({ row: header.row, col: this.#lastCol() }, event.shiftKey, header);
    }
  };

  #pressCell(event: PointerEvent, cell: CellPosition): void {
    this.focusGrid();
    this.#extendTo(cell, event.shiftKey);
    this.#stopDrag?.();
    this.#stopDrag = trackPointer(event, {
      scope: "window",
      onMove: (e) => {
        const over = this.viewport.cellAtPoint(e.clientX, e.clientY);
        if (!over || !this.selection) return;
        this.#extendTo(over, true);
        this.viewport.reveal(over);
      },
      onEnd: () => (this.#stopDrag = null),
    });
  }

  onBodyDoubleClick = (event: MouseEvent): void => {
    const cell = cellOf(event.target);
    if (cell) this.editor.edit(cell);
  };

  /** The arrow of a cell with a list of values, or the one that follows a row. */
  onBodyClick = (event: MouseEvent): void => {
    if (!(event.target instanceof Element)) return;
    const row = cellOf(event.target, "[data-follow]")?.row;
    if (row !== undefined) this.follow(row);
    else if (this.focus && event.target.closest("[data-choose]")) this.editor.edit(this.focus);
  };

  follow(row: number): void {
    this.#inputs.onFollow?.(viewRow(this.view, row));
  }

  /* ---------- menu and inspector ---------- */

  /**
   * Opens the menu of the cell under the pointer. A cell outside the selection becomes the
   * selection first, so the menu never acts on something other than what was pointed at.
   */
  onBodyContextMenu = (event: MouseEvent): void => {
    const at = isField(event.target) ? null : cellOf(event.target);
    if (!at) return;
    event.preventDefault();
    this.#selectUnlessSelected(at);
    this.menu = { x: event.clientX, y: event.clientY, at };
  };

  /** The same menu from the keyboard, for the cell in focus. */
  #openMenuAtFocus(): void {
    const at = this.focus;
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
    this.focusGrid();
  }

  inspect(at: CellPosition): void {
    this.#selectUnlessSelected(at);
    this.inspecting = true;
  }

  closeInspector(): void {
    this.inspecting = false;
    this.focusGrid();
  }
}
