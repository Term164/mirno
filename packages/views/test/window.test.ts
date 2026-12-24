import { describe, expect, it } from "vitest";
import {
  MAX_SCROLL_PX,
  columnAtOffset,
  columnStarts,
  columnWindow,
  editorPlacement,
  itemAtOffset,
  itemTop,
  rowWindow,
  scrollLeftToReveal,
  scrollTopForIndex,
  scrollTopToReveal,
  virtualTop,
} from "../src/grid/window";

const base = { viewport: 560, itemSize: 28, overscan: 4 };

describe("rowWindow", () => {
  it("renders only the visible rows plus overscan", () => {
    const w = rowWindow({ ...base, scrollTop: 0, count: 1000 });
    expect(w.first).toBe(0);
    expect(w.end).toBe(20 + 4);
    expect(w.offset).toBe(0);
    expect(w.scrollHeight).toBe(28000);
    expect(w.scale).toBe(1);
  });

  it("offsets rows by the fractional scroll position", () => {
    const w = rowWindow({ ...base, scrollTop: 100, count: 1000 });
    expect(w.first).toBe(Math.max(0, Math.floor(100 / 28) - 4));
    expect(w.offset).toBe(w.first * 28 - 100);
  });

  it("handles an empty result", () => {
    expect(rowWindow({ ...base, scrollTop: 0, count: 0 })).toEqual({
      first: 0,
      end: 0,
      offset: 0,
      scrollHeight: 0,
      scale: 1,
    });
  });

  it("clamps when the scroll position is past the end", () => {
    const w = rowWindow({ ...base, scrollTop: 10_000_000, count: 100 });
    expect(w.end).toBe(100);
    expect(w.first).toBeLessThan(100);
  });

  it("caps the scroll height for one million rows and still reaches every row", () => {
    const count = 1_000_000;
    const top = rowWindow({ ...base, scrollTop: 0, count });
    expect(top.scrollHeight).toBe(MAX_SCROLL_PX);
    expect(top.scale).toBeGreaterThan(2.7);
    expect(top.first).toBe(0);

    const maxScrollTop = MAX_SCROLL_PX - base.viewport;
    const bottom = rowWindow({ ...base, scrollTop: maxScrollTop, count });
    expect(bottom.end).toBe(count);
    // The last row ends exactly at the bottom of the viewport.
    expect(bottom.offset + (count - bottom.first) * 28).toBeCloseTo(base.viewport, 5);

    const middle = rowWindow({ ...base, scrollTop: maxScrollTop / 2, count });
    expect(middle.first).toBeGreaterThan(450_000);
    expect(middle.first).toBeLessThan(500_000);
    expect(middle.end - middle.first).toBeLessThan(40);
  });

  it("round trips a row through reveal for scaled lists", () => {
    const count = 1_000_000;
    const target = 733_412;
    const scrollTop = scrollTopForIndex(target, { viewport: 560, itemSize: 28, count });
    const w = rowWindow({ ...base, scrollTop, count });
    expect(w.first).toBeLessThanOrEqual(target);
    expect(w.end).toBeGreaterThan(target);
  });
});

describe("reveal", () => {
  it("returns null when the row is visible", () => {
    expect(
      scrollTopToReveal(5, { scrollTop: 0, viewport: 560, itemSize: 28, count: 1000 }),
    ).toBeNull();
  });

  it("scrolls up and down by the least amount", () => {
    expect(scrollTopToReveal(30, { scrollTop: 0, viewport: 560, itemSize: 28, count: 1000 })).toBe(
      31 * 28 - 560,
    );
    expect(scrollTopToReveal(2, { scrollTop: 560, viewport: 560, itemSize: 28, count: 1000 })).toBe(
      56,
    );
  });

  it("maps a reveal on a scaled list back to scrollbar space", () => {
    const input = { scrollTop: 0, viewport: 560, itemSize: 28, count: 1_000_000 };
    const wanted = scrollTopToReveal(999_999, input);
    expect(wanted).not.toBeNull();
    expect(wanted as number).toBeLessThanOrEqual(MAX_SCROLL_PX - 560);
    expect(virtualTop({ ...input, scrollTop: wanted as number })).toBeCloseTo(
      1_000_000 * 28 - 560,
      0,
    );
  });
});

describe("itemAtOffset", () => {
  it("finds the row under a viewport y", () => {
    expect(itemAtOffset(0, { scrollTop: 56, viewport: 560, itemSize: 28, count: 100 })).toBe(2);
    expect(itemAtOffset(30, { scrollTop: 56, viewport: 560, itemSize: 28, count: 100 })).toBe(3);
  });
  it("returns null outside the rows", () => {
    expect(itemAtOffset(500, { scrollTop: 0, viewport: 560, itemSize: 28, count: 3 })).toBeNull();
  });
});

describe("columns", () => {
  const widths = [100, 200, 50, 300, 120];
  const starts = columnStarts(widths);

  it("builds prefix sums", () => {
    expect(starts).toEqual([0, 100, 300, 350, 650, 770]);
  });

  it("windows by horizontal scroll", () => {
    const w = columnWindow(starts, 320, 200, 0);
    expect(w.first).toBe(2);
    expect(w.end).toBe(4);
    expect(w.offset).toBe(300 - 320);
    expect(w.total).toBe(770);
  });

  it("includes overscan without leaving the range", () => {
    const w = columnWindow(starts, 0, 100, 3);
    expect(w.first).toBe(0);
    expect(w.end).toBe(5);
  });

  it("locates a column from an x offset", () => {
    expect(columnAtOffset(starts, 0)).toBe(0);
    expect(columnAtOffset(starts, 299)).toBe(1);
    expect(columnAtOffset(starts, 300)).toBe(2);
    expect(columnAtOffset(starts, 770)).toBeNull();
  });

  it("reveals a column off to the right", () => {
    expect(scrollLeftToReveal(4, starts, 0, 400)).toBe(770 - 400);
    expect(scrollLeftToReveal(0, starts, 0, 400)).toBeNull();
  });
});

describe("the place of a cell editor", () => {
  const input = {
    column: { start: 300, width: 100 },
    scrollLeft: 0,
    minWidth: 160,
    body: { width: 800, height: 400 },
    gutter: 48,
    rowTop: 40,
    itemSize: 28,
  };

  it("opens under a row in the upper half, at least as wide as the least width", () => {
    expect(editorPlacement(input)).toEqual({
      left: 48 + 300,
      width: 160,
      upwards: false,
      edge: 40,
    });
  });

  it("opens above a row in the lower half, measured from the bottom of the body", () => {
    expect(editorPlacement({ ...input, rowTop: 300 })).toEqual({
      left: 348,
      width: 160,
      upwards: true,
      edge: 400 - 300 - 28,
    });
  });

  it("stays inside the body, scrolled or wide", () => {
    expect(editorPlacement({ ...input, column: { start: 700, width: 100 } }).left).toBe(48 + 640);
    expect(editorPlacement({ ...input, scrollLeft: 500 }).left).toBe(48);
    expect(editorPlacement({ ...input, column: { start: 0, width: 2000 } }).width).toBe(800);
  });

  it("measures the top of a rendered row from the window it is in", () => {
    expect(itemTop({ first: 10, offset: -12 }, 12, 28)).toBe(-12 + 56);
  });
});
