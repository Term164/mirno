import { assertNever } from "@mirno/contracts";
import type { NavigationKey } from "./model";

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
  | { kind: "closeInspect" }
  | { kind: "move"; key: NavigationKey; jump: boolean; extend: boolean };

export interface KeyContext {
  inspecting: boolean;
  /** Whether the cells of this grid can be edited at all. */
  editing: boolean;
  resizeStep: number;
  resizeStepLarge: number;
}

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
  }

  if (mod && letter === "a") return { kind: "selectAll" };
  if (mod && input.shiftKey && letter === "c") return { kind: "copy", spreadsheet: false };
  if (mod && input.altKey && input.code === "KeyC") return { kind: "copy", spreadsheet: true };
  if (input.key === " " && (input.shiftKey || mod)) {
    return { kind: input.shiftKey ? "selectRow" : "selectColumn" };
  }
  if (input.key === "F2" && context.editing) return { kind: "edit" };
  if (input.key === "Enter" || input.key === "F2") return { kind: "inspect" };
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
    case "move":
      return false;
    default:
      assertNever(command, "grid command");
      return false;
  }
}
