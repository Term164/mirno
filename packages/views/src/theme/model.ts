/**
 * A theme is data: a name, whether it is light or dark, and one colour for each semantic name.
 * Components read the tokens, as `--mirno-<name>`, and know nothing of themes.
 */

/** The colours every theme sets. `sun` is for the mark only and is never checked as text. */
export const THEME_COLORS = [
  "canvas",
  "surface",
  "rail",
  "ink",
  "muted",
  "rule",
  "edge",
  "accent",
  "on-accent",
  "selected",
  "sun",
  "production",
  "on-production",
  "review",
  "info",
  "success",
] as const;
export type ThemeColor = (typeof THEME_COLORS)[number];

/** The colours of SQL. A theme may leave any of them out and gets the one named here. */
export const SYNTAX_FALLBACKS = {
  keyword: "accent",
  string: "info",
  number: "review",
  comment: "muted",
  type: "ink",
  operator: "muted",
} as const satisfies Record<string, ThemeColor>;
export type SyntaxColor = keyof typeof SYNTAX_FALLBACKS;
export const SYNTAX_COLORS = Object.keys(SYNTAX_FALLBACKS) as SyntaxColor[];

/** What says where a database is, and what a filled button means. They must never look alike. */
export const TONES = ["accent", "production", "review", "info", "success"] as const;
export type Tone = (typeof TONES)[number];

export type ThemeKind = "light" | "dark";

/** Six hexadecimal digits after a number sign, in lower case. Nothing else is a colour here. */
export type Hex = `#${string}`;

export interface Theme {
  /** Stable, and what a saved preference holds. */
  id: string;
  name: string;
  kind: ThemeKind;
  colors: Readonly<Record<ThemeColor, Hex>>;
  syntax?: Readonly<Partial<Record<SyntaxColor, Hex>>>;
}

/** The colour a theme gives a part of SQL, its own or the one it falls back to. */
export function syntaxColor(theme: Pick<Theme, "colors" | "syntax">, part: SyntaxColor): Hex {
  return theme.syntax?.[part] ?? theme.colors[SYNTAX_FALLBACKS[part]];
}
