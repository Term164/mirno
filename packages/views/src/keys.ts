/** Keys that move through a list of items laid out in one direction. */
export type ListKey = "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" | "Home" | "End";

export interface ListNavigation {
  count: number;
  /** "vertical" answers ArrowUp and ArrowDown, "horizontal" ArrowLeft and ArrowRight. */
  axis: "vertical" | "horizontal";
  /** Past the last item the focus goes to the first, and the other way round. */
  wrap?: boolean;
}

const STEP: Record<ListKey, { axis: "vertical" | "horizontal" | null; by: -1 | 0 | 1 }> = {
  ArrowUp: { axis: "vertical", by: -1 },
  ArrowDown: { axis: "vertical", by: 1 },
  ArrowLeft: { axis: "horizontal", by: -1 },
  ArrowRight: { axis: "horizontal", by: 1 },
  Home: { axis: null, by: 0 },
  End: { axis: null, by: 0 },
};

export function isListKey(key: string): key is ListKey {
  return Object.hasOwn(STEP, key);
}

/**
 * The index a key moves to, or null when the key does nothing for this list. `current` may be -1
 * when nothing has focus yet, so the first press lands on the first or last item.
 */
export function nextIndex(current: number, key: string, options: ListNavigation): number | null {
  const { count, axis, wrap = false } = options;
  if (count <= 0 || !isListKey(key)) return null;
  if (key === "Home") return 0;
  if (key === "End") return count - 1;
  const step = STEP[key];
  if (step.axis !== axis) return null;
  const target = current + step.by;
  if (wrap) return ((target % count) + count) % count;
  return Math.min(Math.max(target, 0), count - 1);
}

/**
 * Whether a key belongs to an input method that is still putting a character together. WebKit ends
 * a composition before it reports the Enter that ended it, and only the old key code tells.
 */
export const isComposing = (event: KeyboardEvent): boolean =>
  event.isComposing || event.keyCode === 229;
