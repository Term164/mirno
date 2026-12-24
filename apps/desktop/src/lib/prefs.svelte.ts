import { defaults } from "@mirno/contracts";
import {
  BUILT_IN_THEMES,
  THEME_PROPERTIES,
  isCustomTheme,
  ownTheme,
  parseThemeFile,
  readTheme,
  themeFile,
  themeProperties,
  type Theme,
  type ThemeKind,
} from "@mirno/views/plain";
import { clampSaved, defaultLayout, type SavedLayout } from "./layout";

/** Whether the window is light or dark, or follows the system. */
export type ThemeChoice = "system" | "light" | "dark";
export type Density = "compact" | "comfortable";

export type ThemeAdded = { added: Theme } | { refused: string };

/** Every key of a theme starts like the first, which is how another window knows what changed. */
const KEYS = {
  theme: "mirno.theme",
  themeOf: (kind: ThemeKind) => `mirno.theme.${kind}`,
  customThemes: "mirno.themes",
  /** The colours to paint with before the window's code has loaded. `theme-boot.js` reads it. */
  paint: "mirno.theme.paint",
  density: "mirno.density",
  checkForUpdates: "mirno.checkForUpdates",
  layout: (windowKey: string) => `mirno.layout.${windowKey}`,
  provider: "mirno.provider",
  model: "mirno.model",
} as const;

function read(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function write(key: string, value: string): void {
  try {
    localStorage.setItem(key, value);
  } catch {
    // Storage can be unavailable or full. Preferences then last for this session only.
  }
}

/** Writes a value, or forgets the key when there is none. */
function store(key: string, value: string | null): void {
  if (value !== null) {
    write(key, value);
    return;
  }
  try {
    localStorage.removeItem(key);
  } catch {
    // Storage can be unavailable. Preferences then last for this session only.
  }
}

export function parseLayout(raw: string | null): SavedLayout {
  const fallback = defaultLayout();
  if (!raw) return fallback;
  try {
    const value = JSON.parse(raw) as Partial<SavedLayout>;
    return clampSaved({
      railPx: typeof value.railPx === "number" ? value.railPx : fallback.railPx,
      agentPx: typeof value.agentPx === "number" ? value.agentPx : fallback.agentPx,
      railOpen: typeof value.railOpen === "boolean" ? value.railOpen : null,
      agentOpen: typeof value.agentOpen === "boolean" ? value.agentOpen : null,
      editorSplit: typeof value.editorSplit === "number" ? value.editorSplit : fallback.editorSplit,
    });
  } catch {
    return fallback;
  }
}

const KINDS = ["light", "dark"] as const satisfies readonly ThemeKind[];
const DARK = "(prefers-color-scheme: dark)";

/** The themes a person added, as they were stored. What does not pass the check is left out. */
export function parseCustomThemes(raw: string | null): Theme[] {
  if (!raw) return [];
  let stored: unknown;
  try {
    stored = JSON.parse(raw);
  } catch {
    return [];
  }
  if (!Array.isArray(stored)) return [];
  const themes = new Map<string, Theme>();
  for (const value of stored) {
    const read = readTheme(value);
    if ("theme" in read && !themes.has(read.theme.id)) themes.set(read.theme.id, read.theme);
  }
  return [...themes.values()].slice(0, defaults.themes.customMax);
}

class Preferences {
  readonly windowKey = "main";
  theme = $state<ThemeChoice>("system");
  /** The theme chosen for each kind, by its id. */
  themeIds = $state<Record<ThemeKind, string>>({
    light: ownTheme("light").id,
    dark: ownTheme("dark").id,
  });
  customThemes = $state.raw<readonly Theme[]>([]);
  #systemDark = $state(false);
  #listening = false;
  density = $state<Density>("compact");
  /** Whether Mirno looks for a newer version when it starts. Only a person turns it on. */
  checkForUpdates = $state(false);
  layout = $state<SavedLayout>(defaultLayout());
  provider = $state<string | null>(null);
  model = $state<string | null>(null);

  /** Every theme there is to choose from: those that come with Mirno, then a person's own. */
  get themes(): readonly Theme[] {
    return [...BUILT_IN_THEMES, ...this.customThemes];
  }

  /** The kind that shows now. */
  get shownKind(): ThemeKind {
    if (this.theme !== "system") return this.theme;
    return this.#systemDark ? "dark" : "light";
  }

  /** The theme chosen for a kind. Mirno's own when the chosen one is gone or of the other kind. */
  themeFor(kind: ThemeKind): Theme {
    const chosen = this.themes.find((theme) => theme.id === this.themeIds[kind]);
    return chosen?.kind === kind ? chosen : ownTheme(kind);
  }

  load(): void {
    this.#readLook();
    this.layout = parseLayout(read(KEYS.layout(this.windowKey)));
    this.provider = read(KEYS.provider);
    this.model = read(KEYS.model);
    this.checkForUpdates = read(KEYS.checkForUpdates) === "yes";
    this.#storePaint();
    this.apply();
    this.#listen();
  }

  /** Theme and density, which every window of the app shares. */
  #readLook(): void {
    const theme = read(KEYS.theme);
    this.theme = theme === "light" || theme === "dark" ? theme : "system";
    this.customThemes = parseCustomThemes(read(KEYS.customThemes));
    for (const kind of KINDS) this.themeIds[kind] = read(KEYS.themeOf(kind)) ?? ownTheme(kind).id;
    for (const kind of KINDS) this.themeIds[kind] = this.themeFor(kind).id;
    const density = read(KEYS.density);
    this.density = density === "comfortable" ? density : "compact";
  }

  /** Follows the system, and a change that a person makes in another window of the app. */
  #listen(): void {
    if (this.#listening) return;
    this.#listening = true;
    matchMedia(DARK).addEventListener("change", () => this.apply());
    addEventListener("storage", ({ key }) => {
      if (key !== null && !key.startsWith(KEYS.theme) && key !== KEYS.density) return;
      this.#readLook();
      this.apply();
    });
  }

  /**
   * Writes theme and density onto the document so tokens switch. Mirno's own colours are in the
   * style sheet. Any other theme is set as properties, which win over the style sheet.
   */
  apply(): void {
    const root = document.documentElement;
    this.#systemDark = matchMedia(DARK).matches;
    const kind = this.shownKind;
    const theme = this.themeFor(kind);
    if (this.theme === "system") root.removeAttribute("data-theme");
    else root.setAttribute("data-theme", this.theme);
    root.setAttribute("data-theme-id", theme.id);
    for (const property of THEME_PROPERTIES) root.style.removeProperty(property);
    if (theme !== ownTheme(kind))
      for (const [property, value] of Object.entries(themeProperties(theme)))
        root.style.setProperty(property, value);
    root.setAttribute("data-density", this.density);
  }

  /** Stores what the next start paints with, before it has read any of the above. */
  #storePaint(): void {
    const paint = Object.fromEntries(
      KINDS.map((kind) => {
        const theme = this.themeFor(kind);
        return [kind, theme === ownTheme(kind) ? null : themeProperties(theme)];
      }),
    );
    const text = JSON.stringify(paint);
    // Only when it differs, because every write tells the other windows to read again.
    if (read(KEYS.paint) !== text) write(KEYS.paint, text);
  }

  setTheme(theme: ThemeChoice): void {
    this.theme = theme;
    write(KEYS.theme, theme);
    this.apply();
  }

  /** Chooses the theme of a kind. A theme of the other kind, or one that is gone, is not taken. */
  setThemeFor(kind: ThemeKind, id: string): void {
    this.themeIds[kind] = id;
    this.themeIds[kind] = this.themeFor(kind).id;
    write(KEYS.themeOf(kind), this.themeIds[kind]);
    this.#storePaint();
    this.apply();
  }

  /** Adds a theme from the text of a file and chooses it for its kind. */
  addTheme(text: string): ThemeAdded {
    const read = parseThemeFile(text);
    if ("refused" in read) return read;
    const { theme } = read;
    const same = (other: Theme) => other.name.toLowerCase() === theme.name.toLowerCase();
    if (this.themes.some(same))
      return {
        refused: `There is a theme named ${theme.name} already. Change the name in the file.`,
      };
    const { customMax } = defaults.themes;
    if (this.customThemes.length >= customMax)
      return { refused: `Mirno keeps ${customMax} themes of your own. Remove one first.` };
    this.#storeCustom([...this.customThemes, theme]);
    this.setThemeFor(theme.kind, theme.id);
    return { added: theme };
  }

  /** Removes a theme that a person added. Where it was chosen, Mirno's own takes its place. */
  removeTheme(id: string): void {
    const theme = this.customThemes.find((custom) => custom.id === id);
    if (!theme || !isCustomTheme(theme)) return;
    this.#storeCustom(this.customThemes.filter((custom) => custom !== theme));
    this.setThemeFor(theme.kind, this.themeIds[theme.kind]);
  }

  #storeCustom(themes: readonly Theme[]): void {
    this.customThemes = themes;
    write(KEYS.customThemes, JSON.stringify(themes.map(themeFile)));
  }

  setCheckForUpdates(on: boolean): void {
    this.checkForUpdates = on;
    store(KEYS.checkForUpdates, on ? "yes" : null);
  }

  setDensity(density: Density): void {
    this.density = density;
    write(KEYS.density, density);
    this.apply();
  }

  setLayout(layout: SavedLayout): void {
    this.layout = clampSaved(layout);
    write(KEYS.layout(this.windowKey), JSON.stringify(this.layout));
  }

  setProvider(provider: string | null, model: string | null): void {
    this.provider = provider;
    this.model = model;
    store(KEYS.provider, provider);
    store(KEYS.model, model);
  }
}

export const prefs = new Preferences();
