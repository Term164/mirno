import { defaults, type ShortcutName } from "@mirno/contracts";

export const isMac = typeof navigator !== "undefined" && /Mac|iPhone|iPad/.test(navigator.platform);

export interface ParsedShortcut {
  mod: boolean;
  shift: boolean;
  alt: boolean;
  key: string;
}

/** Parses the CodeMirror style names used in config/defaults.json, such as "Mod-Shift-Enter". */
export function parseShortcut(spec: string): ParsedShortcut {
  const parts = spec.split("-");
  const key = parts.pop() ?? "";
  const names = new Set(parts.map((part) => part.toLowerCase()));
  return {
    mod: names.has("mod"),
    shift: names.has("shift"),
    alt: names.has("alt"),
    key: key.toLowerCase(),
  };
}

export function matchesShortcut(event: KeyboardEvent, spec: string, mac: boolean = isMac): boolean {
  const wanted = parseShortcut(spec);
  const mod = mac ? event.metaKey : event.ctrlKey;
  const other = mac ? event.ctrlKey : event.metaKey;
  if (wanted.mod !== mod || other) return false;
  if (wanted.shift !== event.shiftKey || wanted.alt !== event.altKey) return false;
  return event.key.toLowerCase() === wanted.key;
}

/** Whether a key asks to close a window that has no tabs: Escape, or what closes a tab elsewhere. */
export function asksToClose(event: KeyboardEvent): boolean {
  return event.key === "Escape" || matchesShortcut(event, shortcut("closeTab"));
}

const KEY_NAMES: Record<string, string> = { enter: "Enter", escape: "Esc" };

export function displayShortcut(spec: string, mac: boolean = isMac): string {
  const parsed = parseShortcut(spec);
  const key = KEY_NAMES[parsed.key] ?? parsed.key.toUpperCase();
  if (mac)
    return `${parsed.alt ? "⌥" : ""}${parsed.shift ? "⇧" : ""}${parsed.mod ? "⌘" : ""}${key}`;
  return [parsed.mod ? "Ctrl" : "", parsed.alt ? "Alt" : "", parsed.shift ? "Shift" : "", key]
    .filter(Boolean)
    .join("+");
}

export function shortcut(name: ShortcutName): string {
  return defaults.shortcuts[name];
}

export function shortcutLabel(name: ShortcutName): string {
  return displayShortcut(shortcut(name));
}
