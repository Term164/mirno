import { assertNever } from "@mirno/contracts";
import type { NavigationKey } from "./model";

export const isMac = /Mac|iPhone|iPad/.test(globalThis.navigator?.platform ?? "");

export interface KeyInput {
  key: string;
  code: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}

/** What a key press asks the grid to do. */
export type GridCommand =
  | { kind: "sort"; direction: "asc" | "desc" }
  /** Widens the current column by `step` pixels. Negative narrows it. */
  | { kind: "resize"; step: number }
  | { kind: "clearSort" }
  | { kind: "selectAll" }
  | { kind: "copy"; spreadsheet: boolean }
  | { kind: "selectRow" }
  | { kind: "selectColumn" }
  | { kind: "inspect" }
  | { kind: "edit" }
  /** Shows the row with the rows of other tables that it is connected to. */
  | { kind: "follow" }
  /** Opens the menu of the cell in focus. */
  | { kind: "menu" }
  | { kind: "closeInspect" }
  | { kind: "move"; key: NavigationKey; jump: boolean; extend: boolean };

/** What a grid lets a person do beyond reading. */
export interface GridAbilities {
  /** Whether its cells can be edited at all. */
  editing: boolean;
  /** Whether its rows lead to rows of other tables. */
  following: boolean;
}

export interface KeyContext extends GridAbilities {
  inspecting: boolean;
  resizeStep: number;
  resizeStepLarge: number;
}

/** The key that opens the editor of a cell. */
export const EDIT_KEY = "F2";
/** The keys that follow a row, as `aria-keyshortcuts` writes them. */
const FOLLOW_KEYS = "Alt+Enter";
/** The same for the menu of a cell. */
export const FOLLOW_KEYS_SHOWN = isMac ? "⌥Enter" : "Alt+Enter";

interface KeyHelp {
  /** As `aria-keyshortcuts` writes them. */
  shortcuts: readonly string[];
  sentence: string;
  /** Only for a grid that can do this. */
  only?: keyof GridAbilities;
}

/** What the keys do, in words. The grid's help text and `aria-keyshortcuts` are both read from here. */
const KEY_HELP: readonly KeyHelp[] = [
  { shortcuts: [], sentence: "Arrow keys move between cells." },
  { shortcuts: [], sentence: "Shift extends the selection." },
  {
    shortcuts: ["Control+C"],
    sentence: "Control or Command with C copies exact tab separated values.",
  },
  { shortcuts: ["Control+Alt+C"], sentence: "Adding Alt copies for a spreadsheet." },
  {
    shortcuts: ["Alt+ArrowUp", "Alt+ArrowDown"],
    sentence: "Alt with up or down arrow sorts by the current column.",
  },
  {
    shortcuts: ["Alt+ArrowLeft", "Alt+ArrowRight"],
    sentence: "Alt with left or right arrow resizes the column.",
  },
  { shortcuts: [], sentence: "Enter inspects the value." },
  {
    shortcuts: [FOLLOW_KEYS],
    sentence: "Alt with Enter shows the row with the rows it is connected to.",
    only: "following",
  },
  {
    shortcuts: ["Shift+F10"],
    sentence: "Shift with F10, or a right click, opens a menu to copy the value or its row.",
  },
  {
    shortcuts: [EDIT_KEY],
    sentence: `${EDIT_KEY} edits the value. An edit is not saved until a change is reviewed.`,
    only: "editing",
  },
  {
    shortcuts: [],
    sentence: "Where rows can be deleted, the menu of a cell does that, after a review.",
    only: "editing",
  },
];

const helpFor = (can: GridAbilities) => KEY_HELP.filter(({ only }) => !only || can[only]);

/** The value of `aria-keyshortcuts` for a grid. */
export const keyShortcuts = (can: GridAbilities): string =>
  helpFor(can)
    .flatMap((help) => help.shortcuts)
    .join(" ");

/** What the keys of a grid do, one sentence each, for a list a person reads. */
export const keyHelpLines = (can: GridAbilities): string[] =>
  helpFor(can).map((help) => help.sentence);

/** The sentences that tell a screen reader which keys the grid takes. */
export const keyHelp = (can: GridAbilities): string => keyHelpLines(can).join(" ");

const NAVIGATION: Record<NavigationKey, true> = {
  ArrowUp: true,
  ArrowDown: true,
  ArrowLeft: true,
  ArrowRight: true,
  Home: true,
  End: true,
  PageUp: true,
  PageDown: true,
};

function isNavigationKey(key: string): key is NavigationKey {
  return Object.hasOwn(NAVIGATION, key);
}

/** Reads one key press. Null means the grid leaves the key alone. */
export function gridCommand(input: KeyInput, context: KeyContext): GridCommand | null {
  const mod = input.ctrlKey || input.metaKey;
  const letter = input.key.toLowerCase();

  if (input.altKey && !mod) {
    if (input.key === "ArrowUp" || input.key === "ArrowDown") {
      return { kind: "sort", direction: input.key === "ArrowUp" ? "asc" : "desc" };
    }
    if (input.key === "ArrowLeft" || input.key === "ArrowRight") {
      const size = input.shiftKey ? context.resizeStepLarge : context.resizeStep;
      return { kind: "resize", step: input.key === "ArrowLeft" ? -size : size };
    }
    if (input.key === "Backspace") return { kind: "clearSort" };
    if (input.key === "Enter" && context.following) return { kind: "follow" };
  }

  if (mod && letter === "a") return { kind: "selectAll" };
  if (mod && input.shiftKey && letter === "c") return { kind: "copy", spreadsheet: false };
  if (mod && input.altKey && input.code === "KeyC") return { kind: "copy", spreadsheet: true };
  if (input.key === " " && (input.shiftKey || mod)) {
    return { kind: input.shiftKey ? "selectRow" : "selectColumn" };
  }
  if (input.key === "ContextMenu" || (input.key === "F10" && input.shiftKey && !mod)) {
    return { kind: "menu" };
  }
  if (input.key === EDIT_KEY && context.editing) return { kind: "edit" };
  if (input.key === "Enter" || input.key === EDIT_KEY) return { kind: "inspect" };
  if (input.key === "Escape" && context.inspecting) return { kind: "closeInspect" };

  if (!isNavigationKey(input.key) || input.altKey) return null;
  return { kind: "move", key: input.key, jump: mod, extend: input.shiftKey };
}

/** True for a command that should not reach the window around the grid. */
export function stopsPropagation(command: GridCommand): boolean {
  switch (command.kind) {
    case "closeInspect":
      return true;
    case "sort":
    case "resize":
    case "clearSort":
    case "selectAll":
    case "copy":
    case "selectRow":
    case "selectColumn":
    case "inspect":
    case "edit":
    case "follow":
    case "menu":
    case "move":
      return false;
    default:
      assertNever(command, "grid command");
      return false;
  }
}
