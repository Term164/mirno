import { CATPPUCCIN_THEMES } from "./catppuccin";
import { MIRNO_DARK, MIRNO_LIGHT } from "./mirno";
import type { Theme, ThemeKind } from "./model";

/** The themes that come with Mirno. Its own two are first. */
export const BUILT_IN_THEMES: readonly Theme[] = [MIRNO_LIGHT, MIRNO_DARK, ...CATPPUCCIN_THEMES];

/** Mirno's own theme of a kind. It is what any other choice falls back to. */
export const ownTheme = (kind: ThemeKind): Theme => (kind === "light" ? MIRNO_LIGHT : MIRNO_DARK);
