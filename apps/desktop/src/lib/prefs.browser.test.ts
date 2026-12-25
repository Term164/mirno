import { defaults } from "@mirno/contracts";
import { BUILT_IN_THEMES, themeFile } from "@mirno/views/plain";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { prefs } from "./prefs.svelte";

beforeEach(() => localStorage.clear());

describe("the chosen agent program", () => {
  it("forgets the stored program and model when none is chosen", () => {
    prefs.setProvider("claude", "sonnet");
    expect(localStorage.getItem("mirno.provider")).toBe("claude");
    prefs.setProvider(null, null);
    expect(localStorage.getItem("mirno.provider")).toBeNull();
    expect(localStorage.getItem("mirno.model")).toBeNull();
  });

  it("does not keep the old model beside a new program", () => {
    prefs.setProvider("claude", "sonnet");
    prefs.setProvider("codex", null);
    expect(localStorage.getItem("mirno.provider")).toBe("codex");
    expect(localStorage.getItem("mirno.model")).toBeNull();
  });
});

describe("the models a person used", () => {
  const { modelsShownMax } = defaults.composer;
  afterEach(() => {
    localStorage.removeItem("mirno.usedModels");
    prefs.setProvider(null, null);
    prefs.load();
  });

  it("are kept for each program, the last one first, and no more than are shown", () => {
    for (let n = 0; n <= modelsShownMax; n += 1) prefs.setProvider("claude", `m${n}`);
    prefs.setProvider("codex", "x");
    prefs.setProvider("claude", "m2");
    prefs.setProvider("claude", null);
    prefs.load();
    const used = prefs.usedModels("claude");
    expect(used.slice(0, 2)).toEqual(["m2", `m${modelsShownMax}`]);
    expect(used).toHaveLength(modelsShownMax);
    expect(prefs.usedModels("codex")).toEqual(["x"]);
    expect(prefs.usedModels("other")).toEqual([]);
  });

  it.each(["{", "7", `["a"]`, `{"claude":"x"}`, `{"claude":[1]}`])(
    "are empty when what was stored is broken: %s",
    (broken) => {
      localStorage.setItem("mirno.usedModels", broken);
      prefs.load();
      expect(prefs.usedModels("claude")).toEqual([]);
    },
  );
});

describe("the theme", () => {
  const root = document.documentElement;
  const mocha = BUILT_IN_THEMES.find((theme) => theme.id === "catppuccin-mocha")!;
  const latte = BUILT_IN_THEMES.find((theme) => theme.id === "catppuccin-latte")!;
  const canvas = () => root.style.getPropertyValue("--mirno-canvas");
  const mine = (change: Record<string, unknown> = {}) =>
    JSON.stringify({ ...themeFile(mocha), name: "Mine", ...change });

  afterEach(() => {
    localStorage.clear();
    prefs.load();
  });

  it("is Mirno's own, from the style sheet, until another is chosen", () => {
    prefs.load();
    expect(root.hasAttribute("data-theme")).toBe(false);
    expect(root.dataset["themeId"]).toMatch(/^mirno-(light|dark)$/);
    expect(canvas()).toBe("");
  });

  it("keeps a preference that an older version saved", () => {
    localStorage.setItem("mirno.theme", "dark");
    prefs.load();
    expect(prefs.theme).toBe("dark");
    expect(root.getAttribute("data-theme")).toBe("dark");
    expect(root.dataset["themeId"]).toBe("mirno-dark");
    expect(canvas()).toBe("");
  });

  it("sets the colours of a chosen theme, and takes them off again", () => {
    prefs.setTheme("dark");
    prefs.setThemeFor("dark", mocha.id);
    expect(root.dataset["themeId"]).toBe(mocha.id);
    expect(canvas()).toBe(mocha.colors.canvas);
    expect(root.style.getPropertyValue("--mirno-syntax-string")).toBe(mocha.syntax?.string);
    expect(getComputedStyle(document.body).backgroundColor).not.toBe("");
    prefs.setTheme("light");
    expect(root.dataset["themeId"]).toBe("mirno-light");
    expect(canvas()).toBe("");
    expect(root.style.getPropertyValue("--mirno-syntax-string")).toBe("");
  });

  it("starts with the theme that was chosen for each kind", () => {
    prefs.setThemeFor("light", latte.id);
    prefs.setThemeFor("dark", mocha.id);
    prefs.setTheme("light");
    prefs.load();
    expect(prefs.themeFor("light")).toBe(latte);
    expect(prefs.themeFor("dark")).toBe(mocha);
    expect(canvas()).toBe(latte.colors.canvas);
  });

  it.each([
    ["an unknown theme", "dark", "gone"],
    ["a theme of the other kind", "dark", "catppuccin-latte"],
    ["a theme of the other kind", "light", "catppuccin-mocha"],
  ])("falls back to Mirno's own for %s", (_what, kind, id) => {
    localStorage.setItem("mirno.theme", kind);
    localStorage.setItem(`mirno.theme.${kind}`, id);
    prefs.load();
    expect(root.dataset["themeId"]).toBe(`mirno-${kind}`);
    expect(canvas()).toBe("");
  });

  it.each(["{", `"text"`, `[{"name":"x"}]`, `[1,null]`])(
    "leaves out stored themes that are broken: %s",
    (stored) => {
      localStorage.setItem("mirno.themes", stored);
      localStorage.setItem("mirno.theme", "sepia");
      prefs.load();
      expect(prefs.customThemes).toEqual([]);
      expect(prefs.theme).toBe("system");
    },
  );

  it("adds a theme from a file, chooses it, and removes it again", () => {
    prefs.setTheme("dark");
    const result = prefs.addTheme(mine());
    expect(result).toMatchObject({ added: { id: "custom:Mine", kind: "dark" } });
    expect(root.dataset["themeId"]).toBe("custom:Mine");
    expect(canvas()).toBe(mocha.colors.canvas);
    prefs.load();
    expect(prefs.customThemes.map((theme) => theme.name)).toEqual(["Mine"]);
    expect(root.dataset["themeId"]).toBe("custom:Mine");
    prefs.removeTheme("custom:Mine");
    expect(prefs.customThemes).toEqual([]);
    expect(root.dataset["themeId"]).toBe("mirno-dark");
    expect(localStorage.getItem("mirno.theme.dark")).toBe("mirno-dark");
    expect(localStorage.getItem("mirno.themes")).toBe("[]");
  });

  it("does not remove a theme that comes with Mirno", () => {
    prefs.removeTheme(mocha.id);
    expect(prefs.themes).toContain(mocha);
  });

  it("refuses a second theme of the same name, and more than it keeps", () => {
    expect(prefs.addTheme(mine({ name: "catppuccin MOCHA" }))).toEqual({
      refused: "There is a theme named catppuccin MOCHA already. Change the name in the file.",
    });
    const { customMax } = defaults.themes;
    for (let n = 0; n < customMax; n += 1)
      expect(prefs.addTheme(mine({ name: `Mine ${n}` }))).toHaveProperty("added");
    expect(prefs.addTheme(mine({ name: "One more" }))).toEqual({
      refused: `Mirno keeps ${customMax} themes of your own. Remove one first.`,
    });
    expect(prefs.customThemes).toHaveLength(customMax);
  });

  it("keeps no more stored themes than it would add", () => {
    const many = Array.from({ length: defaults.themes.customMax + 3 }, (_, n) =>
      JSON.parse(mine({ name: `Mine ${n}` })),
    );
    localStorage.setItem("mirno.themes", JSON.stringify(many));
    prefs.load();
    expect(prefs.customThemes).toHaveLength(defaults.themes.customMax);
  });

  it("does not store a theme that was refused", () => {
    const colors = { ...mocha.colors, production: mocha.colors.surface };
    const result = prefs.addTheme(mine({ colors }));
    expect(result).toHaveProperty("refused");
    expect("refused" in result && result.refused).toContain("production on canvas");
    expect(localStorage.getItem("mirno.themes")).toBeNull();
  });

  it("takes a change that was made in another window", () => {
    prefs.load();
    localStorage.setItem("mirno.theme", "dark");
    localStorage.setItem("mirno.theme.dark", mocha.id);
    dispatchEvent(new StorageEvent("storage", { key: "mirno.theme.dark" }));
    expect(root.dataset["themeId"]).toBe(mocha.id);
    dispatchEvent(new StorageEvent("storage", { key: "mirno.layout.main" }));
    expect(root.dataset["themeId"]).toBe(mocha.id);
  });
});

describe("the first frame", () => {
  const root = document.documentElement;
  const mocha = BUILT_IN_THEMES.find((theme) => theme.id === "catppuccin-mocha")!;

  /** Runs the script of `index.html` as a start of the window would. */
  async function boot(): Promise<void> {
    root.removeAttribute("data-theme");
    root.removeAttribute("style");
    const script = document.createElement("script");
    script.src = "/theme-boot.js";
    const done = new Promise((loaded, failed) => {
      script.onload = loaded;
      script.onerror = failed;
    });
    document.head.append(script);
    await done;
    script.remove();
  }

  afterEach(() => {
    localStorage.clear();
    prefs.load();
  });

  it("has the colours of the chosen theme before the preferences load", async () => {
    prefs.setTheme("dark");
    prefs.setThemeFor("dark", mocha.id);
    await boot();
    expect(root.getAttribute("data-theme")).toBe("dark");
    expect(root.style.getPropertyValue("--mirno-canvas")).toBe(mocha.colors.canvas);
    expect(root.style.getPropertyValue("--mirno-accent")).toBe(mocha.colors.accent);
    // The preferences then set the same, so nothing changes when they arrive.
    const before = root.getAttribute("style");
    prefs.load();
    expect(root.getAttribute("style")).toBe(before);
  });

  it("leaves Mirno's own theme to the style sheet", async () => {
    prefs.setThemeFor("dark", mocha.id);
    prefs.setTheme("light");
    await boot();
    expect(root.getAttribute("data-theme")).toBe("light");
    expect(root.getAttribute("style")).toBeNull();
  });

  it("sets nothing but colours, whatever is stored", async () => {
    localStorage.setItem("mirno.theme", "dark");
    localStorage.setItem(
      "mirno.theme.paint",
      JSON.stringify({
        dark: {
          "--mirno-canvas": "#181825;background:url(https://example.test/)",
          "--mirno-ink": "red",
          "--mirno-rail": "#11111b",
          "background-image": "#11111b",
          "--other": "#11111b",
        },
      }),
    );
    await boot();
    expect(root.getAttribute("style")).toBe("--mirno-rail: #11111b;");
    for (const broken of ["{", "7", `{"dark":"x"}`, `{"dark":[1]}`]) {
      localStorage.setItem("mirno.theme.paint", broken);
      await boot();
      expect(root.getAttribute("style")).toBeNull();
    }
  });
});
