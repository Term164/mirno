/**
 * Window maths for the result grid. Browsers cap the height of an element at somewhere between
 * 17.9 and 33.5 million pixels, and one million rows at 28 px is already 28 million. When the
 * real height would pass `maxScroll`, the scrollbar covers a shorter range and each scrollbar
 * pixel stands for several pixels of content. Rows are positioned relative to the viewport, so
 * the visible window is exact whatever the scale.
 */

/** Largest scroll height the grid asks the browser for. Safe in every supported engine. */
export const MAX_SCROLL_PX = 10_000_000;

export interface RowWindowInput {
  scrollTop: number;
  viewport: number;
  itemSize: number;
  count: number;
  overscan: number;
  maxScroll?: number;
}

export interface RowWindow {
  /** First rendered item. */
  first: number;
  /** One past the last rendered item. */
  end: number;
  /** Distance from the viewport top to the top edge of `first`. May be negative. */
  offset: number;
  /** Height of the scrollable spacer. */
  scrollHeight: number;
  /** Content pixels represented by one scrollbar pixel. 1 means no scaling. */
  scale: number;
}

export function totalHeight(count: number, itemSize: number): number {
  return count * itemSize;
}

function virtualScrollRange(total: number, viewport: number): number {
  return Math.max(0, total - viewport);
}

export function scrollScale(
  count: number,
  itemSize: number,
  viewport: number,
  maxScroll = MAX_SCROLL_PX,
): number {
  const total = totalHeight(count, itemSize);
  if (total <= maxScroll) return 1;
  const real = virtualScrollRange(maxScroll, viewport);
  return real === 0 ? 1 : virtualScrollRange(total, viewport) / real;
}

/** Content offset of the top of the viewport for a given scrollbar position. */
export function virtualTop(
  input: Pick<RowWindowInput, "scrollTop" | "viewport" | "itemSize" | "count" | "maxScroll">,
): number {
  const maxScroll = input.maxScroll ?? MAX_SCROLL_PX;
  const total = totalHeight(input.count, input.itemSize);
  const maxTop = virtualScrollRange(total, input.viewport);
  if (total <= maxScroll) return Math.min(Math.max(0, input.scrollTop), maxTop);
  const realRange = virtualScrollRange(maxScroll, input.viewport);
  if (realRange === 0) return 0;
  const ratio = Math.min(1, Math.max(0, input.scrollTop / realRange));
  return ratio * maxTop;
}

export function rowWindow(input: RowWindowInput): RowWindow {
  const { viewport, itemSize, count, overscan } = input;
  const maxScroll = input.maxScroll ?? MAX_SCROLL_PX;
  const total = totalHeight(count, itemSize);
  const scrollHeight = Math.min(total, maxScroll);
  if (count === 0 || itemSize <= 0) {
    return { first: 0, end: 0, offset: 0, scrollHeight: 0, scale: 1 };
  }
  const top = virtualTop({ ...input, maxScroll });
  const firstVisible = Math.floor(top / itemSize);
  const lastVisible = Math.ceil((top + viewport) / itemSize);
  const first = Math.max(0, firstVisible - overscan);
  const end = Math.min(count, lastVisible + overscan);
  return {
    first,
    end,
    offset: first * itemSize - top,
    scrollHeight,
    scale: scrollScale(count, itemSize, viewport, maxScroll),
  };
}

/** Distance from the viewport top to the top edge of a rendered item. */
export function itemTop(
  window: Pick<RowWindow, "first" | "offset">,
  index: number,
  itemSize: number,
): number {
  return window.offset + (index - window.first) * itemSize;
}

export interface EditorPlacementInput {
  /** Where the column starts in the content and how wide it is. */
  column: { start: number; width: number };
  scrollLeft: number;
  /** The least width of the editor. */
  minWidth: number;
  /** Size of the area the rows are drawn in. */
  body: { width: number; height: number };
  /** Width of the row number column, which the editor is placed after. */
  gutter: number;
  /** Top edge of the row being edited, from the top of the body. */
  rowTop: number;
  itemSize: number;
}

export interface EditorPlacement {
  left: number;
  width: number;
  /** The editor opens above the row, because the row is in the lower half. */
  upwards: boolean;
  /** Distance of the editor from the top of the body, or from its bottom when it opens upwards. */
  edge: number;
}

/** Under the cell, or above it in the lower half, so that the whole editor can be seen. */
export function editorPlacement(input: EditorPlacementInput): EditorPlacement {
  const { column, body, rowTop, itemSize } = input;
  const width = Math.min(body.width, Math.max(column.width, input.minWidth));
  const left = Math.max(0, Math.min(column.start - input.scrollLeft, body.width - width));
  const below = rowTop + itemSize / 2 < body.height / 2;
  return {
    left: input.gutter + left,
    width,
    upwards: !below,
    edge: below ? rowTop : body.height - rowTop - itemSize,
  };
}

/** Scrollbar position that brings `index` fully into view, or null when it already is. */
export function scrollTopToReveal(
  index: number,
  input: Pick<RowWindowInput, "scrollTop" | "viewport" | "itemSize" | "count" | "maxScroll">,
): number | null {
  const maxScroll = input.maxScroll ?? MAX_SCROLL_PX;
  const total = totalHeight(input.count, input.itemSize);
  const top = virtualTop(input);
  const rowTop = index * input.itemSize;
  const rowBottom = rowTop + input.itemSize;
  let wanted: number;
  if (rowTop < top) wanted = rowTop;
  else if (rowBottom > top + input.viewport) wanted = rowBottom - input.viewport;
  else return null;
  const maxTop = virtualScrollRange(total, input.viewport);
  wanted = Math.min(Math.max(0, wanted), maxTop);
  if (total <= maxScroll) return wanted;
  const realRange = virtualScrollRange(maxScroll, input.viewport);
  if (maxTop === 0) return 0;
  return (wanted / maxTop) * realRange;
}

/** Scrollbar position that puts `index` at the top. Used by jumps such as Home, End and Page keys. */
export function scrollTopForIndex(
  index: number,
  input: Pick<RowWindowInput, "viewport" | "itemSize" | "count" | "maxScroll">,
): number {
  const maxScroll = input.maxScroll ?? MAX_SCROLL_PX;
  const total = totalHeight(input.count, input.itemSize);
  const maxTop = virtualScrollRange(total, input.viewport);
  const wanted = Math.min(Math.max(0, index * input.itemSize), maxTop);
  if (total <= maxScroll || maxTop === 0) return total <= maxScroll ? wanted : 0;
  return (wanted / maxTop) * virtualScrollRange(maxScroll, input.viewport);
}

/** Item under a viewport y coordinate, or null outside the rows. */
export function itemAtOffset(
  y: number,
  input: Pick<RowWindowInput, "scrollTop" | "viewport" | "itemSize" | "count" | "maxScroll">,
): number | null {
  const top = virtualTop(input);
  const index = Math.floor((top + y) / input.itemSize);
  return index >= 0 && index < input.count ? index : null;
}

export interface ColumnWindow {
  first: number;
  end: number;
  /** Distance from the viewport left edge to the left edge of `first`. */
  offset: number;
  total: number;
}

export function columnStarts(widths: readonly number[]): number[] {
  const starts: number[] = new Array(widths.length + 1);
  let running = 0;
  for (let i = 0; i < widths.length; i += 1) {
    starts[i] = running;
    running += widths[i] ?? 0;
  }
  starts[widths.length] = running;
  return starts;
}

function lowerBound(starts: readonly number[], x: number): number {
  let lo = 0;
  let hi = starts.length - 1;
  while (lo < hi) {
    const mid = (lo + hi) >> 1;
    if ((starts[mid] ?? 0) <= x) lo = mid + 1;
    else hi = mid;
  }
  return lo;
}

export function columnWindow(
  starts: readonly number[],
  scrollLeft: number,
  viewport: number,
  overscan: number,
): ColumnWindow {
  const count = starts.length - 1;
  const total = starts[count] ?? 0;
  if (count <= 0) return { first: 0, end: 0, offset: 0, total: 0 };
  const firstVisible = Math.max(0, lowerBound(starts, scrollLeft) - 1);
  const lastVisible = Math.min(count, lowerBound(starts, scrollLeft + viewport));
  const first = Math.max(0, firstVisible - overscan);
  const end = Math.min(count, lastVisible + overscan);
  return { first, end, offset: (starts[first] ?? 0) - scrollLeft, total };
}

export function columnAtOffset(starts: readonly number[], x: number): number | null {
  const count = starts.length - 1;
  if (x < 0 || x >= (starts[count] ?? 0)) return null;
  return Math.max(0, lowerBound(starts, x) - 1);
}

export function scrollLeftToReveal(
  column: number,
  starts: readonly number[],
  scrollLeft: number,
  viewport: number,
): number | null {
  const left = starts[column] ?? 0;
  const right = starts[column + 1] ?? left;
  if (left < scrollLeft) return left;
  if (right > scrollLeft + viewport) return Math.max(0, right - viewport);
  return null;
}
