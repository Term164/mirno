import { describe, expect, it } from "vitest";
import {
  copyAnnouncement,
  filterAnnouncement,
  copyNotice,
  scopeLabel,
  scopeText,
  truncationText,
} from "../src/grid/announce";
import {
  EDIT_KEY,
  gridCommand,
  keyHelp,
  keyShortcuts,
  stopsPropagation,
  type KeyInput,
} from "../src/grid/keys";
import { MAX_COLUMN_WIDTH, MIN_COLUMN_WIDTH, withWidth } from "../src/grid/model";
import { nextIndex } from "../src/keys";

const press = (key: string, extra: Partial<KeyInput> = {}): KeyInput => ({
  key,
  code: key.length === 1 ? `Key${key.toUpperCase()}` : key,
  ctrlKey: false,
  metaKey: false,
  altKey: false,
  shiftKey: false,
  ...extra,
});
const context = { inspecting: false, editing: false, resizeStep: 16, resizeStepLarge: 64 };

describe("grid key commands", () => {
  it("sorts with Alt and the up and down arrows", () => {
    expect(gridCommand(press("ArrowUp", { altKey: true }), context)).toEqual({
      kind: "sort",
      direction: "asc",
    });
    expect(gridCommand(press("ArrowDown", { altKey: true }), context)).toEqual({
      kind: "sort",
      direction: "desc",
    });
  });

  it("resizes with Alt and the side arrows, in larger steps with Shift", () => {
    expect(gridCommand(press("ArrowLeft", { altKey: true }), context)).toEqual({
      kind: "resize",
      step: -16,
    });
    expect(gridCommand(press("ArrowRight", { altKey: true, shiftKey: true }), context)).toEqual({
      kind: "resize",
      step: 64,
    });
  });

  it("selects and copies with Control or Command", () => {
    expect(gridCommand(press("a", { metaKey: true }), context)).toEqual({ kind: "selectAll" });
    expect(gridCommand(press("c", { ctrlKey: true, shiftKey: true }), context)).toEqual({
      kind: "copy",
      spreadsheet: false,
    });
    expect(gridCommand(press("c", { ctrlKey: true, altKey: true }), context)).toEqual({
      kind: "copy",
      spreadsheet: true,
    });
    expect(gridCommand(press(" ", { shiftKey: true }), context)).toEqual({ kind: "selectRow" });
    expect(gridCommand(press(" ", { ctrlKey: true }), context)).toEqual({ kind: "selectColumn" });
  });

  it("edits with F2 where cells can be edited, and Enter always inspects", () => {
    const editing = { ...context, editing: true };
    expect(gridCommand(press("F2"), editing)).toEqual({ kind: "edit" });
    expect(gridCommand(press("F2"), context)).toEqual({ kind: "inspect" });
    expect(gridCommand(press("Enter"), editing)).toEqual({ kind: "inspect" });
  });

  it("moves, extends and jumps", () => {
    expect(gridCommand(press("ArrowDown", { shiftKey: true }), context)).toEqual({
      kind: "move",
      key: "ArrowDown",
      jump: false,
      extend: true,
    });
    expect(gridCommand(press("End", { ctrlKey: true }), context)).toEqual({
      kind: "move",
      key: "End",
      jump: true,
      extend: false,
    });
  });

  it("closes the inspector with Escape only while it is open", () => {
    expect(gridCommand(press("Escape"), context)).toBeNull();
    const open = gridCommand(press("Escape"), { ...context, inspecting: true });
    expect(open).toEqual({ kind: "closeInspect" });
    expect(open && stopsPropagation(open)).toBe(true);
  });

  it("leaves other keys alone", () => {
    expect(gridCommand(press("x"), context)).toBeNull();
    expect(gridCommand(press("PageDown", { altKey: true }), context)).toBeNull();
  });
});

describe("list navigation", () => {
  const vertical = { count: 4, axis: "vertical" as const };
  it("clamps by default and wraps on request", () => {
    expect(nextIndex(3, "ArrowDown", vertical)).toBe(3);
    expect(nextIndex(3, "ArrowDown", { ...vertical, wrap: true })).toBe(0);
    expect(nextIndex(0, "ArrowUp", { ...vertical, wrap: true })).toBe(3);
    expect(nextIndex(-1, "ArrowDown", vertical)).toBe(0);
  });
  it("ignores keys of the other axis and empty lists", () => {
    expect(nextIndex(1, "ArrowLeft", vertical)).toBeNull();
    expect(nextIndex(0, "ArrowDown", { count: 0, axis: "vertical" })).toBeNull();
    expect(nextIndex(2, "Home", vertical)).toBe(0);
    expect(nextIndex(2, "End", vertical)).toBe(3);
  });
});

describe("grid wording and widths", () => {
  it("keeps widths inside the limits", () => {
    expect(withWidth([100, 100], 1, 5)).toEqual([100, MIN_COLUMN_WIDTH]);
    expect(withWidth([100, 100], 0, 5000)).toEqual([MAX_COLUMN_WIDTH, 100]);
  });

  it("says what a copy covered and what to watch for", () => {
    const base = { rows: 1, cols: 2, incomplete: false, formulaRisk: false };
    expect(copyAnnouncement(base, { headers: false, spreadsheet: false })).toBe(
      "Copied 1 row, 2 columns.",
    );
    expect(
      copyAnnouncement({ ...base, formulaRisk: true }, { headers: true, spreadsheet: false }),
    ).toContain("Use Copy selection for spreadsheets");
    expect(
      copyAnnouncement({ ...base, formulaRisk: true }, { headers: true, spreadsheet: true }),
    ).not.toContain("formula");
  });

  it("describes the scope of the loaded rows", () => {
    expect(scopeText({ rowCount: 10, loadedCount: 4 }, false)).toContain("4 of 10");
    expect(scopeText({ rowCount: 1, loadedCount: 1 }, false)).toContain("only row");
    expect(scopeText({ rowCount: 10, loadedCount: 10 }, true)).toContain("before it stopped");
    expect(filterAnnouncement("  ", 1, 2)).toBe("Filter cleared.");
    expect(truncationText("byteLimit")).toContain("size limit");
    expect(truncationText("rowLimit")).toContain("row limit");
  });

  it("says the same in a few words for the toolbar", () => {
    expect(scopeLabel({ rowCount: 14, loadedCount: 14 }, false, null)).toBeNull();
    expect(scopeLabel({ rowCount: 7883, loadedCount: 7883 }, true, null)).toBe("First 7,883 rows");
    expect(scopeLabel({ rowCount: 7883, loadedCount: 1000 }, false, null)).toBe(
      "1,000 of 7,883 rows loaded",
    );
    expect(scopeLabel({ rowCount: 7883, loadedCount: 7883 }, true, 11)).toBe(
      "11 of 7,883 loaded rows",
    );
  });

  it("says what a copy took, short enough to sit next to the button", () => {
    expect(copyNotice({ rows: 1, cols: 1 })).toBe("Copied 1 value");
    expect(copyNotice({ rows: 3, cols: 2 })).toBe("Copied 3 rows, 2 columns");
  });

  it("opens the menu of a cell from the keyboard", () => {
    expect(gridCommand(press("F10", { shiftKey: true }), context)).toEqual({ kind: "menu" });
    expect(gridCommand(press("ContextMenu"), context)).toEqual({ kind: "menu" });
    expect(gridCommand(press("F10"), context)).toBeNull();
  });
});

describe("following a row", () => {
  const enter = press("Enter", { altKey: true });

  it("takes Alt and Enter, where the rows lead somewhere", () => {
    expect(gridCommand(enter, { ...context, following: true })).toEqual({ kind: "follow" });
    expect(gridCommand(enter, context)).toEqual({ kind: "inspect" });
    expect(keyHelp({ ...READS, following: true })).toMatch(/Alt with Enter/);
    expect(keyHelp(READS)).not.toMatch(/Alt with Enter/);
  });
});

/** A grid that only reads. */
const READS = { editing: false, following: false };

describe("the key help", () => {
  it("lists only shortcuts that do something, and F2 only for a grid that can be edited", () => {
    for (const can of [READS, { editing: true, following: true }]) {
      // Control+C is the browser's copy event, which the grid answers itself.
      for (const shortcut of keyShortcuts(can)
        .split(" ")
        .filter((s) => s !== "Control+C")) {
        const parts = shortcut.split("+");
        const key = parts.at(-1)!;
        const input = press(key.length === 1 ? key.toLowerCase() : key, {
          ctrlKey: parts.includes("Control"),
          altKey: parts.includes("Alt"),
          shiftKey: parts.includes("Shift"),
          code: key.length === 1 ? `Key${key}` : key,
        });
        expect(gridCommand(input, { ...context, ...can }), shortcut).not.toBeNull();
      }
    }
    expect(keyShortcuts(READS)).not.toContain(EDIT_KEY);
    expect(keyShortcuts({ ...READS, editing: true }).split(" ")).toContain(EDIT_KEY);
    expect(keyHelp(READS)).not.toContain(EDIT_KEY);
    expect(keyHelp({ ...READS, editing: true })).toContain(`${EDIT_KEY} edits the value.`);
  });
});
