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

/** One preference as it is kept: its key, what its text means and how it is written. */
interface Stored<T> {
  readonly key: string;
  read(): T;
  write(value: T): void;
}

/** `text` gives null for a value that is not kept, such as the usual one. */
function stored<T>(
  key: string,
  parse: (raw: string | null) => T,
  text: (value: T) => string | null,
): Stored<T> {
  return {
    key,
    read: () => {
      try {
        return parse(localStorage.getItem(key));
      } catch {
        return parse(null);
      }
    },
    write: (value) => {
      const written = text(value);
      try {
        if (written === null) localStorage.removeItem(key);
        else localStorage.setItem(key, written);
      } catch {
        // Storage can be unavailable or full. Preferences then last for this session only.
      }
    },
  };
}

const text = (key: string): Stored<string | null> =>
  stored<string | null>(
    key,
    (raw) => raw,
    (value) => value,
  );

/** One of a few words. Anything else that was stored counts as the first of them. */
const word = <const T extends string>(key: string, usual: T, ...others: T[]): Stored<T> =>
  stored(
    key,
    (raw) => others.find((other) => other === raw) ?? usual,
    (value) => value,
  );

/** Every key of a theme starts like this, which is how another window knows what changed. */
const THEME_KEY = "mirno.theme";

const STORED = {
  theme: word<ThemeChoice>(THEME_KEY, "system", "light", "dark"),
  themeOf: { light: text(`${THEME_KEY}.light`), dark: text(`${THEME_KEY}.dark`) },
  customThemes: stored("mirno.themes", parseCustomThemes, (themes) =>
    JSON.stringify(themes.map(themeFile)),
  ),
  /** The colours to paint with before the window's code has loaded. `theme-boot.js` reads it. */
  paint: text(`${THEME_KEY}.paint`),
  density: word<Density>("mirno.density", "compact", "comfortable"),
  checkForUpdates: stored(
    "mirno.checkForUpdates",
    (raw) => raw === "yes",
    (on) => (on ? "yes" : null),
  ),
  welcomed: stored(
    "mirno.welcomed",
    (raw) => raw === "yes",
    (seen) => (seen ? "yes" : null),
  ),
  provider: text("mirno.provider"),
  model: text("mirno.model"),
  effort: text("mirno.effort"),
  usedModels: stored("mirno.usedModels", parseUsedModels, JSON.stringify),
};

/** The models a person used of each program, by their ids, the last one first. */
type UsedModels = Readonly<Record<string, readonly string[]>>;

function parseUsedModels(raw: string | null): UsedModels {
  const value: unknown = JSON.parse(raw ?? "{}");
  if (typeof value !== "object" || value === null) return {};
  const lists = Object.entries(value).filter(
    ([, ids]) => Array.isArray(ids) && ids.every((id) => typeof id === "string"),
  );
  return Object.fromEntries(lists) as UsedModels;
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
  readonly #storedLayout = stored("mirno.layout.main", parseLayout, JSON.stringify);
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
  /** Whether the welcome of the first start was seen or skipped. */
  welcomed = $state(false);
  layout = $state<SavedLayout>(defaultLayout());
  provider = $state<string | null>(null);
  model = $state<string | null>(null);
  /** How hard a model should think, where it can. Null leaves that to the program. */
  effort = $state<string | null>(null);
  #usedModels = $state.raw<UsedModels>({});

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
    this.layout = this.#storedLayout.read();
    this.provider = STORED.provider.read();
    this.model = STORED.model.read();
    this.effort = STORED.effort.read();
    this.#usedModels = STORED.usedModels.read();
    this.checkForUpdates = STORED.checkForUpdates.read();
    this.welcomed = STORED.welcomed.read();
    this.#storePaint();
    this.apply();
    this.#listen();
  }

  /** Theme and density, which every window of the app shares. */
  #readLook(): void {
    this.theme = STORED.theme.read();
    this.customThemes = STORED.customThemes.read();
    for (const kind of KINDS)
      this.themeIds[kind] = STORED.themeOf[kind].read() ?? ownTheme(kind).id;
    for (const kind of KINDS) this.themeIds[kind] = this.themeFor(kind).id;
    this.density = STORED.density.read();
  }

  /** Follows the system, and a change that a person makes in another window of the app. */
  #listen(): void {
    if (this.#listening) return;
    this.#listening = true;
    matchMedia(DARK).addEventListener("change", () => this.apply());
    addEventListener("storage", ({ key }) => {
      if (key !== null && !key.startsWith(THEME_KEY) && key !== STORED.density.key) return;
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
    const wanted = JSON.stringify(paint);
    // Only when it differs, because every write tells the other windows to read again.
    if (STORED.paint.read() !== wanted) STORED.paint.write(wanted);
  }

  setTheme(theme: ThemeChoice): void {
    this.theme = theme;
    STORED.theme.write(theme);
    this.apply();
  }

  /** Chooses the theme of a kind. A theme of the other kind, or one that is gone, is not taken. */
  setThemeFor(kind: ThemeKind, id: string): void {
    this.themeIds[kind] = id;
    this.themeIds[kind] = this.themeFor(kind).id;
    STORED.themeOf[kind].write(this.themeIds[kind]);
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
    STORED.customThemes.write([...themes]);
  }

  setCheckForUpdates(on: boolean): void {
    this.checkForUpdates = on;
    STORED.checkForUpdates.write(on);
  }

  setWelcomed(seen: boolean): void {
    this.welcomed = seen;
    STORED.welcomed.write(seen);
  }

  setDensity(density: Density): void {
    this.density = density;
    STORED.density.write(density);
    this.apply();
  }

  setLayout(layout: SavedLayout): void {
    this.layout = clampSaved(layout);
    this.#storedLayout.write(this.layout);
  }

  setProvider(provider: string | null, model: string | null): void {
    this.provider = provider;
    this.model = model;
    STORED.provider.write(provider);
    STORED.model.write(model);
    if (provider !== null && model !== null) this.#keepUsed(provider, model);
  }

  usedModels(provider: string): readonly string[] {
    return this.#usedModels[provider] ?? [];
  }

  #keepUsed(provider: string, model: string): void {
    const others = this.usedModels(provider).filter((id) => id !== model);
    const used = [model, ...others].slice(0, defaults.composer.modelsShownMax);
    this.#usedModels = { ...this.#usedModels, [provider]: used };
    STORED.usedModels.write(this.#usedModels);
  }

  setEffort(effort: string | null): void {
    this.effort = effort;
    STORED.effort.write(effort);
  }
}

export const prefs = new Preferences();
