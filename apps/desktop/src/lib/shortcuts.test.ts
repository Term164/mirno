import { describe, expect, it } from "vitest";
import { defaults } from "@mirno/contracts";
import {
  asksToClose,
  displayShortcut,
  isMac,
  matchesShortcut,
  parseShortcut,
  shortcut,
} from "./shortcuts";

type Init = Partial<Pick<KeyboardEvent, "metaKey" | "ctrlKey" | "shiftKey" | "altKey">> & {
  key: string;
};
const key = (init: Init) =>
  ({ metaKey: false, ctrlKey: false, shiftKey: false, altKey: false, ...init }) as KeyboardEvent;

describe("shortcuts", () => {
  it("reads every shortcut from the defaults", () => {
    expect(shortcut("commandPalette")).toBe(defaults.shortcuts.commandPalette);
    expect(parseShortcut("Mod-Shift-Enter")).toEqual({
      mod: true,
      shift: true,
      alt: false,
      key: "enter",
    });
  });

  it("matches Mod as Command on a Mac and Control elsewhere", () => {
    expect(matchesShortcut(key({ key: "k", metaKey: true }), "Mod-k", true)).toBe(true);
    expect(matchesShortcut(key({ key: "k", ctrlKey: true }), "Mod-k", true)).toBe(false);
    expect(matchesShortcut(key({ key: "k", ctrlKey: true }), "Mod-k", false)).toBe(true);
    expect(matchesShortcut(key({ key: "k", metaKey: true }), "Mod-k", false)).toBe(false);
  });

  it("closes a window without tabs by Escape and by what closes a tab", () => {
    expect(asksToClose(key({ key: "Escape" }))).toBe(true);
    const held = { key: "w", metaKey: isMac, ctrlKey: !isMac };
    expect(asksToClose(key(held))).toBe(true);
    expect(asksToClose(key({ ...held, shiftKey: true }))).toBe(false);
    expect(asksToClose(key({ key: "w" }))).toBe(false);
  });

  it("does not match when an extra modifier is held", () => {
    expect(
      matchesShortcut(key({ key: "Enter", metaKey: true, shiftKey: true }), "Mod-Enter", true),
    ).toBe(false);
    expect(
      matchesShortcut(
        key({ key: "Enter", metaKey: true, shiftKey: true }),
        "Mod-Shift-Enter",
        true,
      ),
    ).toBe(true);
  });

  it("matches a bare key", () => {
    expect(matchesShortcut(key({ key: "Escape" }), "Escape", true)).toBe(true);
    expect(matchesShortcut(key({ key: "Escape", metaKey: true }), "Escape", true)).toBe(false);
  });

  it("formats for each platform", () => {
    expect(displayShortcut("Mod-Shift-Enter", true)).toBe("⇧⌘Enter");
    expect(displayShortcut("Mod-Shift-Enter", false)).toBe("Ctrl+Shift+Enter");
    expect(displayShortcut("Escape", false)).toBe("Esc");
  });
});
