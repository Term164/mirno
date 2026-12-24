import { MIXED } from "./check";
import { MIRNO_DARK, MIRNO_LIGHT } from "./mirno";
import {
  SYNTAX_COLORS,
  SYNTAX_FALLBACKS,
  THEME_COLORS,
  TONES,
  syntaxColor,
  type Hex,
  type Theme,
} from "./model";

const PREFIX = "--mirno-";

/** Every custom property a theme can set. What a theme leaves out has to be taken off again. */
export const THEME_PROPERTIES: readonly string[] = [
  ...THEME_COLORS.map((name) => `${PREFIX}${name}`),
  ...SYNTAX_COLORS.map((name) => `${PREFIX}syntax-${name}`),
];

/** The custom properties that give an element, and all inside it, the colours of a theme. */
export function themeProperties(theme: Pick<Theme, "colors" | "syntax">): Record<string, Hex> {
  const set: Record<string, Hex> = {};
  for (const name of THEME_COLORS) set[`${PREFIX}${name}`] = theme.colors[name];
  for (const name of SYNTAX_COLORS)
    if (theme.syntax?.[name]) set[`${PREFIX}syntax-${name}`] = syntaxColor(theme, name);
  return set;
}

/** The shadow below a menu: a trace of the ink on a light theme, black on a dark one. */
const SHADOW = {
  light: `color-mix(in srgb, var(${PREFIX}ink) 18%, transparent)`,
  dark: "rgb(0 0 0 / 0.5)",
} as const;

function block(selector: string, theme: Theme, indent = ""): string {
  const lines = [
    `color-scheme: ${theme.kind};`,
    ...THEME_COLORS.map((name) => `${PREFIX}${name}: ${theme.colors[name]};`),
    `${PREFIX}shadow-color: ${SHADOW[theme.kind]};`,
  ];
  const selectors = selector.split(", ").join(`,\n${indent}`);
  return `${indent}${selectors} {\n${lines.map((line) => `${indent}  ${line}\n`).join("")}${indent}}`;
}

const over = (name: string, share: number, below: string) =>
  `color-mix(in srgb, var(${PREFIX}${name}) ${share}%, ${below})`;

/**
 * The style sheet of Mirno's own colours, as `colors.css` holds it. Light is the default, dark
 * follows the system, and `data-theme` on an element sets either for everything inside it. Any
 * other theme is these same properties, set on the document by the window.
 */
export function colorsCss(): string {
  const surface = `var(${PREFIX}surface)`;
  const mixed = [
    `${PREFIX}hover: ${over("ink", MIXED.hover, "transparent")};`,
    `${PREFIX}active: ${over("ink", MIXED.active, "transparent")};`,
    `${PREFIX}header-fill: ${over("ink", MIXED.headerFill, surface)};`,
    ...TONES.map((tone) => `${PREFIX}${tone}-wash: ${over(tone, MIXED.wash[tone], surface)};`),
    `${PREFIX}focus: var(${PREFIX}accent);`,
    ...SYNTAX_COLORS.map(
      (name) => `${PREFIX}syntax-${name}: var(${PREFIX}${SYNTAX_FALLBACKS[name]});`,
    ),
  ];
  return [
    `/*
 * Written by test/theme-css.test.ts from src/theme/mirno.ts and the shares in src/theme/check.ts.
 * Change those, then run \`pnpm --filter @mirno/views exec vitest run -u theme-css\`.
 */`,
    block(':root, [data-theme="light"]', MIRNO_LIGHT),
    `@media (prefers-color-scheme: dark) {\n${block(':root:not([data-theme="light"])', MIRNO_DARK, "  ")}\n}`,
    block(':root[data-theme="dark"], [data-theme="dark"]', MIRNO_DARK),
    `/* Mixed where a theme is set, so that an element with a theme of its own gets its own. */
:root,
[data-theme] {
${mixed.map((line) => `  ${line}\n`).join("")}}`,
    "",
  ]
    .join("\n\n")
    .replace(/\n\n$/, "\n");
}
