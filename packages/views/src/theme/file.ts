import { defaults } from "@mirno/contracts";
import { inert } from "../format/inert";
import { problemText, themeProblems } from "./check";
import { HEX } from "./color";
import {
  SYNTAX_COLORS,
  THEME_COLORS,
  type Hex,
  type SyntaxColor,
  type Theme,
  type ThemeColor,
} from "./model";

/** The version of the format, and what marks a file as a theme of Mirno. */
const FORMAT = 1;
const KEYS = ["mirnoTheme", "name", "kind", "colors", "syntax"];
const CUSTOM = "custom:";
/** How many problems of a theme are named. One that fails everywhere has dozens. */
const NAMED = 3;

export type ThemeFileResult = { theme: Theme } | { refused: string };

const refused = (why: string): ThemeFileResult => ({ refused: why });
const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === "object" && value !== null && !Array.isArray(value);

/** Whether a theme was added by a person. */
export const isCustomTheme = (theme: Pick<Theme, "id">) => theme.id.startsWith(CUSTOM);

/**
 * Reads a group of colours. Only the names that are known, and only six hexadecimal digits: a
 * value is written into a style, so nothing that could be more than a colour gets through.
 */
function colorsOf<Name extends string>(
  value: unknown,
  group: string,
  names: readonly Name[],
  required: boolean,
): Partial<Record<Name, Hex>> | string {
  if (!isRecord(value)) return `"${group}" must be a group of colours.`;
  const unknown = Object.keys(value).find((key) => !(names as readonly string[]).includes(key));
  if (unknown !== undefined)
    return `"${group}" has a colour that Mirno does not know: ${inert(unknown).slice(0, defaults.themes.nameMaxChars)}.`;
  const colors: Partial<Record<Name, Hex>> = {};
  for (const name of names) {
    const color = value[name];
    if (color === undefined) {
      if (required) return `"${group}" has no colour for ${name}.`;
      continue;
    }
    if (typeof color !== "string" || !HEX.test(color.toLowerCase()))
      return `${name} in "${group}" is not a colour. Write it as # and six digits, such as #1e1e2e.`;
    colors[name] = color.toLowerCase() as Hex;
  }
  return colors;
}

/**
 * Reads what a theme file holds, once it is parsed. Strict: anything that is not in the format is
 * a reason to refuse, and so is a theme whose colours cannot be read or told apart.
 */
export function readTheme(value: unknown): ThemeFileResult {
  const { nameMaxChars } = defaults.themes;
  if (!isRecord(value)) return refused("The file does not hold a theme.");
  if (value["mirnoTheme"] !== FORMAT)
    return refused(
      `This is not a theme for Mirno. A theme file starts with "mirnoTheme": ${FORMAT}.`,
    );
  const unknown = Object.keys(value).find((key) => !KEYS.includes(key));
  if (unknown !== undefined)
    return refused(
      `The file has a part that Mirno does not know: ${inert(unknown).slice(0, nameMaxChars)}.`,
    );

  const name = typeof value["name"] === "string" ? value["name"].trim() : "";
  if (name === "") return refused("The theme has no name.");
  if ([...name].length > nameMaxChars)
    return refused(`The name of the theme is longer than ${nameMaxChars} characters.`);
  if (inert(name) !== name || /[\n\t]/.test(name))
    return refused("The name of the theme has a character that cannot be shown.");

  const kind = value["kind"];
  if (kind !== "light" && kind !== "dark") return refused(`"kind" must be "light" or "dark".`);

  const colors = colorsOf<ThemeColor>(value["colors"], "colors", THEME_COLORS, true);
  if (typeof colors === "string") return refused(colors);
  const syntax =
    value["syntax"] === undefined
      ? {}
      : colorsOf<SyntaxColor>(value["syntax"], "syntax", SYNTAX_COLORS, false);
  if (typeof syntax === "string") return refused(syntax);

  const theme: Theme = {
    id: `${CUSTOM}${name}`,
    name,
    kind,
    colors: colors as Record<ThemeColor, Hex>,
    ...(Object.keys(syntax).length > 0 ? { syntax } : {}),
  };
  const problems = themeProblems(theme);
  if (problems.length > 0) {
    const named = problems.slice(0, NAMED).map(problemText).join(" ");
    const more = problems.length - NAMED;
    return refused(more > 0 ? `${named} ${more} more of this kind.` : named);
  }
  return { theme };
}

/** Reads the text of a theme file. */
export function parseThemeFile(text: string): ThemeFileResult {
  const { fileMaxBytes } = defaults.themes;
  if (new TextEncoder().encode(text).length > fileMaxBytes)
    return refused(
      `The file is larger than ${Math.floor(fileMaxBytes / 1024)} KB. A theme is far smaller.`,
    );
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return refused("The file is not JSON.");
  }
  return readTheme(value);
}

/** A theme as its file holds it: the name, the kind and the colours. */
export function themeFile(theme: Theme): Record<string, unknown> {
  return {
    mirnoTheme: FORMAT,
    name: theme.name,
    kind: theme.kind,
    colors: Object.fromEntries(THEME_COLORS.map((name) => [name, theme.colors[name]])),
    ...(theme.syntax ? { syntax: theme.syntax } : {}),
  };
}

/** The text of a theme file, to keep or to start a new theme from. */
export function themeFileText(theme: Theme): string {
  return `${JSON.stringify(themeFile(theme), null, 2)}\n`;
}
