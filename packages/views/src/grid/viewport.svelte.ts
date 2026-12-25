import { defaults, type ResultColumn } from "@mirno/contracts";
import { untrack } from "svelte";
import { trackPointer } from "../drag";
import { initialWidths, withWidth, type CellPosition } from "./model";
import type { RowSource } from "./rows.svelte";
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

const { grid: settings } = defaults;

/** What the grid has. Each is read when it is needed, so nothing else makes the view follow. */
export interface ViewportInputs {
  readonly columns: readonly ResultColumn[];
  readonly source: RowSource;
  readonly rowHeight: number;
  /** Rows of the grid as it is filtered. */
  readonly count: number;
  /** The cell the person is on. */
  readonly focus: CellPosition | null;
}

/** Which rows and columns are on the screen, how wide the columns are, and where a point is. */
export class GridViewport {
  readonly #grid: ViewportInputs;

  scroller = $state<HTMLDivElement>();
  scrollTop = $state(0);
  scrollLeft = $state(0);
  width = $state(800);
  height = $state(400);
  widths = $state<number[]>([]);
  /** A width a person chose stays when more rows arrive. */
  #userSized = false;

  constructor(grid: ViewportInputs) {
    this.#grid = grid;
  }

  readonly gutter = settings.gutterPx;

  /** Whether there is any value to take a width from. */
  #hasRows = $derived.by(() => this.#grid.source.loadedCount > 0);
  /** Whether any column says what type the database gives it. A computed column does not. */
  hasTypes = $derived.by(() => this.#grid.columns.some((column) => column.databaseType !== ""));
  headerH = $derived.by(
    () =>
      this.#grid.rowHeight + settings.headerExtraPx + (this.hasTypes ? settings.headerTypePx : 0),
  );
  bodyH = $derived(Math.max(0, this.height - this.headerH));
  bodyW = $derived(Math.max(0, this.width - this.gutter));
  rows = $derived(rowWindow({ ...this.#rowBox(), overscan: settings.overscanRows }));
  starts = $derived(columnStarts(this.widths));
  cols = $derived(columnWindow(this.starts, this.scrollLeft, this.bodyW, settings.overscanCols));

  /** Called once while the component is being set up. */
  install(): void {
    $effect(() => {
      const element = this.scroller;
      if (!element) return;
      const measure = () => this.#measure(element);
      // It reads what it writes, and must run again only for another element.
      untrack(measure);
      const watcher = new ResizeObserver(measure);
      watcher.observe(element);
      return () => watcher.disconnect();
    });

    $effect(() => {
      const { columns, source } = this.#grid;
      void this.#hasRows;
      if (this.#userSized && this.widths.length === columns.length) return;
      untrack(() => {
        this.widths = initialWidths(columns, source);
        this.#userSized = false;
      });
    });

    $effect(() => {
      this.#grid.source.ensure?.(this.rows.first, this.rows.end);
    });
  }

  #rowBox() {
    const { rowHeight, count } = this.#grid;
    return { scrollTop: this.scrollTop, viewport: this.bodyH, itemSize: rowHeight, count };
  }

  /**
   * A grid that gets smaller, because the inspector opened below it or the window shrank, keeps the
   * cell the person is on in view. Its row and its column are looked at apart: a row they had
   * scrolled away from stays away, and so does a column.
   */
  #measure(element: HTMLElement): void {
    const { focus } = this.#grid;
    const { clientWidth, clientHeight } = element;
    const row = focus !== null && clientHeight < this.height && this.#topFor(focus) === null;
    const column = focus !== null && clientWidth < this.width && this.#leftFor(focus) === null;
    this.width = clientWidth;
    this.height = clientHeight;
    if (focus && (row || column)) this.reveal(focus, { row, column });
  }

  /* ---------- scrolling ---------- */

  scrolled(element: HTMLElement): void {
    this.scrollTop = element.scrollTop;
    this.scrollLeft = element.scrollLeft;
  }

  toTop(): void {
    if (this.scroller) this.scroller.scrollTop = 0;
  }

  /** Where to scroll to for the whole row to be shown. `null` when it is. */
  #topFor({ row }: CellPosition): number | null {
    return scrollTopToReveal(row, this.#rowBox());
  }

  #leftFor({ col }: CellPosition): number | null {
    return scrollLeftToReveal(col, this.starts, this.scrollLeft, this.bodyW);
  }

  reveal(position: CellPosition, axes = { row: true, column: true }): void {
    const { scroller } = this;
    if (!scroller) return;
    const top = axes.row ? this.#topFor(position) : null;
    const left = axes.column ? this.#leftFor(position) : null;
    if (top !== null) scroller.scrollTop = top;
    if (left !== null) scroller.scrollLeft = left;
    if (top !== null) this.scrollTop = scroller.scrollTop;
    if (left !== null) this.scrollLeft = scroller.scrollLeft;
  }

  /** Puts a row at the top, so that the end of a jump is easy to find. */
  jumpTo(row: number): void {
    const { scroller } = this;
    if (!scroller) return;
    scroller.scrollTop = scrollTopForIndex(row, this.#rowBox());
    this.scrollTop = scroller.scrollTop;
  }

  /** The top of a row in the body. */
  topOf(row: number): number {
    return itemTop(this.rows, row, this.#grid.rowHeight);
  }

  isRowShown(row: number): boolean {
    const top = this.topOf(row);
    return top + this.#grid.rowHeight > 0 && top < this.bodyH;
  }

  /** How far Page Up and Page Down go. */
  get pageRows(): number {
    return Math.max(1, Math.floor(this.bodyH / this.#grid.rowHeight) - 1);
  }

  /** The cell at a point of the window, or the nearest one when the point is outside. */
  cellAtPoint(clientX: number, clientY: number): CellPosition | null {
    const { scroller } = this;
    if (!scroller || this.#grid.count === 0) return null;
    const rect = scroller.getBoundingClientRect();
    const x = clientX - rect.left - this.gutter + this.scrollLeft;
    const y = clientY - rect.top - this.headerH;
    const row = itemAtOffset(Math.max(0, Math.min(y, this.bodyH - 1)), this.#rowBox());
    const end = this.starts[this.#grid.columns.length] ?? 1;
    const col = columnAtOffset(this.starts, Math.max(0, Math.min(x, end - 1)));
    return row === null || col === null ? null : { row, col };
  }

  /* ---------- column widths ---------- */

  /** Where a column starts on the screen, counted from the first one. */
  leftOf(col: number): number {
    return (this.starts[col] ?? 0) - this.scrollLeft;
  }

  widthOf(col: number): number {
    return this.widths[col] ?? settings.defaultColumnPx;
  }

  resize(col: number, width: number): void {
    this.widths = withWidth(this.widths, col, width);
    this.#userSized = true;
  }

  /** As wide as its values need. */
  fit(col: number): void {
    const { columns, source } = this.#grid;
    const column = columns[col];
    if (!column) return;
    const fitted = initialWidths([column], source, settings.fitSampleRows)[0];
    if (fitted !== undefined) this.resize(col, fitted);
  }

  startResize(event: PointerEvent, col: number): void {
    event.preventDefault();
    event.stopPropagation();
    const startX = event.clientX;
    const startWidth = this.widthOf(col);
    trackPointer(event, { onMove: (e) => this.resize(col, startWidth + e.clientX - startX) });
  }

  /** Other columns get widths of their own. */
  forgetWidths(): void {
    this.#userSized = false;
  }
}
