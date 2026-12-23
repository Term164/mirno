import { insideTauri } from "./transport/shared";

/** A second window: the same page, told by its address which surface it is and what to show. */
export function surfaceAddress(
  surface: "setup" | "review",
  target: Readonly<Record<string, string | null>>,
  base: string,
): string {
  const url = new URL(base);
  url.search = "";
  url.hash = "";
  url.searchParams.set("surface", surface);
  for (const [name, value] of Object.entries(target)) {
    if (value) url.searchParams.set(name, value);
  }
  return url.toString();
}

/**
 * Shows the window after the service agreed to it. On the desktop the host has already opened it.
 * In the browser the page opens the address itself, in one named tab for each surface that is
 * reused. Returns false when the browser blocked the tab.
 */
export function openSurfacePage(
  surface: "setup" | "review",
  target: Readonly<Record<string, string | null>>,
): boolean {
  if (insideTauri()) return true;
  return window.open(surfaceAddress(surface, target, location.href), `mirno-${surface}`) !== null;
}

/** What to tell the person when the browser blocked the tab. */
export const TAB_BLOCKED = {
  code: "CAPABILITY_DISABLED",
  message: "Your browser blocked the new tab. Allow pop-ups for this page and try again.",
} as const;
