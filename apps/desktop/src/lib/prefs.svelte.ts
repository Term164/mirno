import { clampSaved, defaultLayout, type SavedLayout } from "./layout";

export type ThemeChoice = "system" | "light" | "dark";
export type Density = "compact" | "comfortable";

const KEYS = {
  theme: "mirno.theme",
  density: "mirno.density",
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

class Preferences {
  readonly windowKey = "main";
  theme = $state<ThemeChoice>("system");
  density = $state<Density>("compact");
  layout = $state<SavedLayout>(defaultLayout());
  provider = $state<string | null>(null);
  model = $state<string | null>(null);

  load(): void {
    const theme = read(KEYS.theme);
    if (theme === "light" || theme === "dark" || theme === "system") this.theme = theme;
    const density = read(KEYS.density);
    if (density === "compact" || density === "comfortable") this.density = density;
    this.layout = parseLayout(read(KEYS.layout(this.windowKey)));
    this.provider = read(KEYS.provider);
    this.model = read(KEYS.model);
    this.apply();
  }

  /** Writes theme and density onto the document so tokens switch. */
  apply(): void {
    const root = document.documentElement;
    if (this.theme === "system") root.removeAttribute("data-theme");
    else root.setAttribute("data-theme", this.theme);
    root.setAttribute("data-density", this.density);
  }

  setTheme(theme: ThemeChoice): void {
    this.theme = theme;
    write(KEYS.theme, theme);
    this.apply();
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
