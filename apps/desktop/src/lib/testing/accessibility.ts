import axe from "axe-core";
import { afterEach, beforeEach, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { defaultLayout } from "../layout";
import { prefs } from "../prefs.svelte";
import { ownTheme } from "@mirno/views/plain";
import type { Scenes } from "./scenes";

const STANDARDS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"];

/** The page of a test has no title and no language of its own. `index.html` has both. */
const OF_THE_PAGE = ["document-title", "html-has-lang"];

/** A menu opens in the body and takes the focus, so it needs no landmark around it. */
const MENU = "[data-bits-floating-content-wrapper]";

/** WCAG 1.4.11, and the design language for "meaningful control boundaries". */
const EDGE_CONTRAST = 3;

/** WCAG 1.4.3, for the hint in an empty field. */
const TEXT_CONTRAST = 4.5;

const CONTROLS = "button, input, select, textarea, summary, a[href], [tabindex='0']";

const nameOf = (element: Element): string => {
  const name = element.getAttribute("aria-label") ?? element.textContent;
  return `${element.tagName.toLowerCase()}.${element.className} "${name.trim().slice(0, 40)}"`;
};

/** The controls a person can reach and see now. What a dialog covers cannot be reached. */
function reachable(): HTMLElement[] {
  const dialog = document.querySelector("[role='dialog']");
  return [...(dialog ?? document).querySelectorAll<HTMLElement>(CONTROLS)].filter(
    (element) =>
      element.checkVisibility({ visibilityProperty: true }) && !element.matches(":disabled"),
  );
}

/** What axe finds wrong with what is on the screen, one line for each element. */
export async function standardProblems(): Promise<string[]> {
  const { violations } = await axe.run(document.body, {
    runOnly: STANDARDS,
    resultTypes: ["violations"],
    elementRef: true,
    rules: {
      ...Object.fromEntries(OF_THE_PAGE.map((rule) => [rule, { enabled: false }])),
      // Off by default. The design language asks for 24 px as well.
      "target-size": { enabled: true },
    },
  });
  return violations.flatMap(({ id, nodes }) =>
    nodes.flatMap(({ element, target, any, all, none }) => {
      if (id === "region" && element?.matches(MENU)) return [];
      const why = [...any, ...all, ...none].map((check) => check.message).join(" ");
      return [`${id}: ${target.join(" ")}: ${why}`];
    }),
  );
}

type Rgba = [red: number, green: number, blue: number, alpha: number];

const pixel = document.createElement("canvas").getContext("2d", { willReadFrequently: true })!;

/** Reads any CSS colour, also a mixed one. */
function rgba(color: string): Rgba {
  pixel.clearRect(0, 0, 1, 1);
  pixel.fillStyle = color;
  pixel.fillRect(0, 0, 1, 1);
  const [red, green, blue, alpha] = pixel.getImageData(0, 0, 1, 1).data;
  return [red!, green!, blue!, alpha! / 255];
}

const over = (top: Rgba, below: Rgba): Rgba => {
  const mix = (i: 0 | 1 | 2) => top[i] * top[3] + below[i] * (1 - top[3]);
  return [mix(0), mix(1), mix(2), 1];
};

/** The colour behind an element, with every half transparent layer on the way down. */
function behind(element: Element | null): Rgba {
  if (!element) return [255, 255, 255, 1];
  const own = rgba(getComputedStyle(element).backgroundColor);
  return own[3] === 1 ? own : over(own, behind(element.parentElement));
}

function luminance([red, green, blue]: Rgba): number {
  const linear = (value: number) => {
    const part = value / 255;
    return part <= 0.04045 ? part / 12.92 : ((part + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * linear(red) + 0.7152 * linear(green) + 0.0722 * linear(blue);
}

function contrast(a: Rgba, b: Rgba): number {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x) as [number, number];
  return (light + 0.05) / (dark + 0.05);
}

/** Controls that are drawn with an edge or a fill that hardly shows on what lies behind them. */
export function faintEdges(): string[] {
  return reachable().flatMap((element) => {
    const style = getComputedStyle(element);
    const around = behind(element.parentElement);
    const edge = rgba(style.borderTopColor);
    const drawn = parseFloat(style.borderTopWidth) > 0 && edge[3] > 0;
    if (!drawn) return [];
    const best = Math.max(contrast(over(edge, around), around), contrast(behind(element), around));
    return best < EDGE_CONTRAST ? [`edge ${best.toFixed(2)}:1: ${nameOf(element)}`] : [];
  });
}

/** Empty fields whose hint hardly shows. axe does not look at hints. */
export function faintHints(): string[] {
  return reachable().flatMap((element) => {
    if (!element.matches(":placeholder-shown")) return [];
    const hint = getComputedStyle(element, "::placeholder");
    const [red, green, blue, alpha] = rgba(hint.color);
    const ground = behind(element);
    const drawn = over([red, green, blue, alpha * parseFloat(hint.opacity)], ground);
    const found = contrast(drawn, ground);
    return found < TEXT_CONTRAST ? [`hint ${found.toFixed(2)}:1: ${nameOf(element)}`] : [];
  });
}

/** How an element and what is drawn around it look. */
function look(element: Element): string {
  const read = (of: Element, part?: string) => {
    const s = getComputedStyle(of, part);
    return [s.outline, s.border, s.boxShadow, s.backgroundColor, s.content, s.width, s.height];
  };
  const parts = [read(element), read(element, "::before"), read(element, "::after")];
  for (let up = element.parentElement, i = 0; up && i < 3; up = up.parentElement, i += 1)
    parts.push(read(up));
  return JSON.stringify(parts);
}

/** Controls that look the same with and without the focus of the keyboard. */
export async function hiddenFocus(): Promise<string[]> {
  // The focus shows only after a key, as for a person who uses the keyboard.
  await userEvent.keyboard("{Shift}");
  const found: string[] = [];
  for (const element of reachable()) {
    if (element.tabIndex < 0) continue;
    if (document.activeElement instanceof HTMLElement) document.activeElement.blur();
    const before = look(element);
    element.focus({ preventScroll: true });
    if (document.activeElement !== element) continue;
    if (look(element) === before) found.push(`focus does not show: ${nameOf(element)}`);
  }
  return found;
}

/** What does not fit into the window. A person who zooms in cannot reach it. */
export function overflow(): string[] {
  const wider = document.documentElement.scrollWidth - innerWidth;
  return wider > 0 ? [`the page is ${wider} px wider than the window`] : [];
}

type Axis = "overflowX" | "overflowY";

/** Whether something around an element scrolls this way, or the page itself does. */
function scrolls(element: Element | null, axis: Axis): boolean {
  if (element) {
    return (
      /auto|scroll/.test(getComputedStyle(element)[axis]) || scrolls(element.parentElement, axis)
    );
  }
  return axis === "overflowY" && document.documentElement.scrollHeight > innerHeight;
}

/** Controls that lie outside the window where nothing scrolls to them. */
export function cutOff(): string[] {
  return reachable().flatMap((element) => {
    const { left, right, top, bottom, width } = element.getBoundingClientRect();
    const besides = left < -1 || right > innerWidth + 1;
    const aboveOrBelow = top < -1 || bottom > innerHeight + 1;
    const forReaders = width <= 1;
    const lost =
      (besides && !scrolls(element.parentElement, "overflowX")) ||
      (aboveOrBelow && !scrolls(element.parentElement, "overflowY"));
    return lost && !forReaders ? [`outside the window: ${nameOf(element)}`] : [];
  });
}

/** Tables that have no room left for a single row. */
export function lostRows(): string[] {
  return [...document.querySelectorAll("[role='grid']")].flatMap((grid) => {
    const { height } = grid.getBoundingClientRect();
    const [header, row] = [...grid.querySelectorAll("[role='row']")].map(
      (part) => part.getBoundingClientRect().height,
    );
    return header && row && height < header + row
      ? [`the grid is ${height} px high and shows no row`]
      : [];
  });
}

export interface Screen {
  width: number;
  height: number;
  theme: "light" | "dark";
  /** The id of a theme of that kind. Mirno's own without it. */
  palette?: string;
}

/** Opens every scene on a screen of this kind and expects nothing to be wrong with it. */
export function checkScenes(scenes: Scenes, { width, height, theme, palette }: Screen): void {
  const own = ownTheme(theme).id;
  beforeEach(async () => {
    await page.viewport(width, height);
    prefs.setTheme(theme);
    prefs.setThemeFor(theme, palette ?? own);
    prefs.setLayout(defaultLayout());
  });
  afterEach(() => {
    prefs.setThemeFor(theme, own);
    prefs.setTheme("system");
    prefs.setLayout(defaultLayout());
  });

  // A name that is misspelt would otherwise test Mirno's own colours and pass.
  it("shows the theme it is meant to", () => {
    expect(document.documentElement.getAttribute("data-theme-id")).toBe(palette ?? own);
  });

  it.each(Object.keys(scenes))("%s", async (name) => {
    await scenes[name]!();
    // What fades in has its own colours only at the end.
    await Promise.all(document.getAnimations().map((a) => a.finished.catch(() => undefined)));
    expect([
      ...(await standardProblems()),
      ...faintEdges(),
      ...faintHints(),
      ...overflow(),
      ...cutOff(),
      ...lostRows(),
      ...(await hiddenFocus()),
    ]).toEqual([]);
  });
}
