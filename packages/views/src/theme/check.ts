import { defaults } from "@mirno/contracts";
import { contrast, difference, luminance, mix } from "./color";
import {
  SYNTAX_COLORS,
  TONES,
  syntaxColor,
  type Hex,
  type Theme,
  type ThemeColor,
  type Tone,
} from "./model";

/**
 * The colours that the style sheet mixes from a theme, as the share of the first colour. The
 * style sheet is written from these numbers, so the check below reads what the window draws.
 */
export const MIXED = {
  /** Ink over whatever lies below. */
  hover: 6,
  active: 10,
  /** Ink over the surface, for the head of a table and a control that is switched off. */
  headerFill: 6,
  /** Each tone over the surface, behind a badge or a notice of that tone. */
  wash: { accent: 10, production: 10, review: 12, info: 10, success: 12 },
} as const satisfies Record<string, number | Record<Tone, number>>;

const GROUNDS = ["canvas", "surface", "rail"] as const satisfies readonly ThemeColor[];

/**
 * The tones that say where a query runs and what a filled button does. Each pair must look
 * different. `success` is never the colour of a target, so it is only held apart from production.
 */
const KEPT_APART: readonly (readonly [Tone, Tone])[] = [
  ["production", "accent"],
  ["production", "review"],
  ["production", "info"],
  ["production", "success"],
  ["accent", "info"],
  ["accent", "review"],
  ["info", "review"],
];

export type ThemeProblem =
  | { kind: "text" | "boundary"; color: string; on: string; found: number; needed: number }
  | { kind: "alike"; color: Tone; other: Tone }
  | { kind: "inverted"; says: Theme["kind"] };

type Checked = Pick<Theme, "kind" | "colors" | "syntax">;

/**
 * Everything that would make a theme hard or unsafe to read, in the order of the list of colours.
 * Empty for a theme that may be used. Built-in themes are tested with it, and a theme from a file
 * is refused by it, so both are held to the same pairs.
 *
 * Text needs 4.5:1 and the edge of a control 3:1 on every ground they are drawn on: the three
 * surfaces, a selection, a hovered row, the head of a table and the wash of each tone.
 */
export function themeProblems(theme: Checked): ThemeProblem[] {
  const { colors } = theme;
  const { textContrast, boundaryContrast, toneDifference } = defaults.themes;
  const problems: ThemeProblem[] = [];

  const lightSurface = luminance(colors.surface) > luminance(colors.ink);
  if (lightSurface !== (theme.kind === "light"))
    problems.push({ kind: "inverted", says: theme.kind });

  const fills: [name: string, fill: Hex][] = [
    ...GROUNDS.map((name): [string, Hex] => [name, colors[name]]),
    ["selected", colors.selected],
    ["the head of a table", mix(colors.ink, colors.surface, MIXED.headerFill)],
    ...GROUNDS.map((name): [string, Hex] => [
      `a hovered row on ${name}`,
      mix(colors.ink, colors[name], MIXED.hover),
    ]),
  ];
  const pressed = GROUNDS.map((name): [string, Hex] => [
    `a pressed row on ${name}`,
    mix(colors.ink, colors[name], MIXED.active),
  ]);
  const washes = TONES.map((tone): [string, Hex] => [
    `the wash of ${tone}`,
    mix(colors[tone], colors.surface, MIXED.wash[tone]),
  ]);

  const read = (kind: "text" | "boundary", color: string, value: Hex, on: string, fill: Hex) => {
    const needed = kind === "text" ? textContrast : boundaryContrast;
    const found = contrast(value, fill);
    if (found < needed) problems.push({ kind, color, on, found, needed });
  };

  for (const color of ["ink", "muted", ...TONES] as const)
    for (const [on, fill] of fills) read("text", color, colors[color], on, fill);
  for (const [on, fill] of pressed) read("text", "ink", colors.ink, on, fill);
  TONES.forEach((tone, index) => {
    const [on, fill] = washes[index] as [string, Hex];
    for (const color of [tone, "ink", "muted"] as const)
      read("text", color, colors[color], on, fill);
  });
  read("text", "on-accent", colors["on-accent"], "accent", colors.accent);
  read("text", "on-production", colors["on-production"], "production", colors.production);
  // A tooltip is the window turned around.
  read("text", "canvas", colors.canvas, "ink", colors.ink);
  // A button keeps its outline on a notice, on a selection and in a hovered row.
  for (const [on, fill] of [...fills, ...washes]) read("boundary", "edge", colors.edge, on, fill);

  const code = fills.filter(([name]) =>
    ["surface", "selected", "a hovered row on surface"].includes(name),
  );
  for (const part of SYNTAX_COLORS) {
    // A part that is left out is the colour it falls back to, which is checked above.
    if (theme.syntax?.[part] === undefined) continue;
    for (const [on, fill] of code)
      read("text", `syntax.${part}`, syntaxColor(theme, part), on, fill);
  }

  for (const [color, other] of KEPT_APART)
    if (difference(colors[color], colors[other]) < toneDifference)
      problems.push({ kind: "alike", color, other });

  return problems;
}

const ratio = (value: number) => `${(Math.floor(value * 10) / 10).toFixed(1)}:1`;

/** One problem as a sentence that names the colour to change. */
export function problemText(problem: ThemeProblem): string {
  switch (problem.kind) {
    case "text":
      return `${problem.color} on ${problem.on} has a contrast of ${ratio(problem.found)}. Text needs ${ratio(problem.needed)}.`;
    case "boundary":
      return `${problem.color} on ${problem.on} has a contrast of ${ratio(problem.found)}. The edge of a control needs ${ratio(problem.needed)}.`;
    case "alike":
      return `${problem.color} and ${problem.other} look too much alike. They tell one target or action from another.`;
    case "inverted":
      return problem.says === "light"
        ? "The theme says it is light, but ink is lighter than surface."
        : "The theme says it is dark, but ink is darker than surface.";
  }
}
