import type { TransitionConfig } from "svelte/transition";

/**
 * Lets something that takes the place of something else come in softly, for `in:appear`. Its time
 * is the one of the theme, which is none for a person who asked for less motion.
 */
export function appear(node: Element): TransitionConfig {
  const time = getComputedStyle(node).getPropertyValue("--mirno-duration-pane");
  return { duration: Number.parseFloat(time) || 0, css: (t) => `opacity: ${t}` };
}
