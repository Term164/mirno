import { nextIndex } from "./keys";

export interface RovingOptions {
  orientation: "horizontal" | "vertical";
  wrap?: boolean;
  /** Which children take part. Tabs by default. */
  selector?: string;
  /** Called with the item the arrow key moved to, after it took the focus. */
  onMove: (index: number) => void;
}

/**
 * An attachment: `<div role="tablist" {@attach roving({...})}>`. Arrow, Home and End keys move
 * the focus along the items of a tab list or a menu bar. It finds the items itself, so no
 * component needs ids to focus the next one.
 */
export function roving(options: RovingOptions): (node: HTMLElement) => () => void {
  return (node) => {
    function onKeydown(event: KeyboardEvent): void {
      const items = [...node.querySelectorAll<HTMLElement>(options.selector ?? '[role="tab"]')];
      const current = items.findIndex(
        (item) => item === event.target || item.contains(event.target as Node),
      );
      if (current < 0) return;
      const moved = nextIndex(current, event.key, {
        count: items.length,
        axis: options.orientation,
        wrap: options.wrap ?? false,
      });
      if (moved === null) return;
      event.preventDefault();
      items[moved]?.focus();
      options.onMove(moved);
    }

    node.addEventListener("keydown", onKeydown);
    return () => node.removeEventListener("keydown", onKeydown);
  };
}
