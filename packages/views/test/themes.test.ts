import { defaults } from "@mirno/contracts";
import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";
import { problemText, themeProblems } from "../src/theme/check";
import { contrast, difference, mix } from "../src/theme/color";
import { themeProperties } from "../src/theme/css";
import { parseThemeFile, themeFile, themeFileText } from "../src/theme/file";
import { MIRNO_DARK, MIRNO_LIGHT } from "../src/theme/mirno";
import { SYNTAX_COLORS, THEME_COLORS, type Theme } from "../src/theme/model";
import { BUILT_IN_THEMES } from "../src/theme/themes";

const text = (change: (file: Record<string, unknown>) => unknown) =>
  JSON.stringify(change(structuredClone(themeFile(MIRNO_DARK))));
const colors = (change: Record<string, unknown>) =>
  text((file) => ({ ...file, colors: { ...(file["colors"] as object), ...change } }));
const refusal = (file: string) => {
  const result = parseThemeFile(file);
  return "refused" in result ? result.refused : "";
};

describe("the arithmetic of colours", () => {
  it("measures contrast as WCAG does", () => {
    expect(contrast("#000000", "#ffffff")).toBeCloseTo(21, 5);
    expect(contrast("#767676", "#ffffff")).toBeCloseTo(4.54, 2);
  });

  it("mixes as the style sheet does", () => {
    expect(mix("#000000", "#ffffff", 50)).toBe("#808080");
    expect(mix("#ff0000", "#0000ff", 10)).toBe("#1a00e6");
  });

  it("finds black and white as far apart as two colours can be", () => {
    expect(difference("#000000", "#ffffff")).toBeCloseTo(1, 3);
    expect(difference("#78ddc4", "#78ddc4")).toBe(0);
  });
});

describe("every theme that comes with Mirno", () => {
  it("has a name and an id of its own", () => {
    expect(new Set(BUILT_IN_THEMES.map((theme) => theme.id)).size).toBe(BUILT_IN_THEMES.length);
    expect(new Set(BUILT_IN_THEMES.map((theme) => theme.name)).size).toBe(BUILT_IN_THEMES.length);
  });

  // The pairs a person reads to know where a change goes: the words Production, Sandbox and
  // Local, the notices and the button that approves. One function holds them all.
  it.each(BUILT_IN_THEMES.map((theme) => [theme.name, theme] as const))(
    "%s can be read on every ground, and its tones can be told apart",
    (_name, theme) => {
      expect(themeProblems(theme).map(problemText)).toEqual([]);
    },
  );

  it.each(BUILT_IN_THEMES.map((theme) => [theme.name, theme] as const))(
    "%s keeps the button that approves apart from every other",
    (_name, { colors: c }) => {
      const { boundaryContrast, textContrast, toneDifference } = defaults.themes;
      expect(contrast(c["on-production"], c.production)).toBeGreaterThanOrEqual(textContrast);
      for (const ground of [c.canvas, c.surface, c.rail])
        expect(contrast(c.production, ground)).toBeGreaterThanOrEqual(boundaryContrast);
      expect(difference(c.production, c.accent)).toBeGreaterThanOrEqual(toneDifference);
    },
  );

  it.each(BUILT_IN_THEMES.map((theme) => [theme.name, theme] as const))(
    "%s is a file that Mirno itself would take",
    (_name, theme) => {
      const read = parseThemeFile(themeFileText(theme));
      expect(read).toEqual({ theme: { ...theme, id: `custom:${theme.name}` } });
    },
  );
});

describe("the check of a theme", () => {
  const broken = (change: Partial<Theme["colors"]>): Theme => ({
    ...MIRNO_LIGHT,
    colors: { ...MIRNO_LIGHT.colors, ...change },
  });
  const found = (theme: Theme) => themeProblems(theme).map(problemText).join("\n");

  it("names the colour that cannot be read and the ground it is on", () => {
    expect(found(broken({ production: "#d20f39" }))).toContain(
      "production on selected has a contrast of 4.4:1. Text needs 4.5:1.",
    );
    expect(found(broken({ muted: "#8c8fa1" }))).toContain("muted on canvas has a contrast of");
  });

  it("asks less of an edge than of text", () => {
    const { edge, rail } = MIRNO_LIGHT.colors;
    expect(contrast(edge, rail)).toBeLessThan(defaults.themes.textContrast);
    expect(found(MIRNO_LIGHT)).toBe("");
    expect(found(broken({ edge: "#c0c8c4" }))).toContain("The edge of a control needs 3.0:1.");
  });

  it("refuses a Production that looks like another target", () => {
    expect(found(broken({ production: MIRNO_LIGHT.colors.review }))).toContain(
      "production and review look too much alike.",
    );
  });

  it("checks the label of the button that approves", () => {
    expect(found(broken({ "on-production": "#e08a8f" }))).toContain("on-production on production");
  });

  it("does not look at the sun, which is for the mark only", () => {
    expect(found(broken({ sun: MIRNO_LIGHT.colors.surface }))).toBe("");
  });

  it("checks a colour of SQL only when the theme sets it", () => {
    expect(found({ ...MIRNO_LIGHT, syntax: { string: "#40a02b" } })).toContain(
      "syntax.string on surface",
    );
  });

  it("refuses a theme whose kind is the wrong way round", () => {
    expect(found({ ...MIRNO_LIGHT, kind: "dark" })).toContain("The theme says it is dark");
  });
});

describe("a theme file", () => {
  it("is read back as it was written", () => {
    expect(parseThemeFile(text((file) => ({ ...file, name: "Mine" })))).toEqual({
      theme: { ...MIRNO_DARK, id: "custom:Mine", name: "Mine" },
    });
  });

  it("takes capital letters in a colour and keeps small ones", () => {
    const read = parseThemeFile(colors({ canvas: "#101E21" }));
    expect("theme" in read && read.theme.colors.canvas).toBe("#101e21");
  });

  it.each([
    ["text that is not JSON", "{", "The file is not JSON."],
    ["a list", "[]", "The file does not hold a theme."],
    ["another kind of file", `{"name":"x"}`, "This is not a theme for Mirno."],
    ["a later format", text((file) => ({ ...file, mirnoTheme: 2 })), "This is not a theme"],
    ["a part it does not know", text((file) => ({ ...file, css: "x" })), "does not know: css."],
    ["no name", text((file) => ({ ...file, name: "  " })), "The theme has no name."],
    ["a name that is not text", text((file) => ({ ...file, name: 4 })), "The theme has no name."],
    ["a kind it does not know", text((file) => ({ ...file, kind: "dim" })), `"kind" must be`],
    ["no colours", text((file) => ({ ...file, colors: [] })), `"colors" must be a group`],
    ["a missing colour", colors({ rule: undefined }), `"colors" has no colour for rule.`],
    ["a colour it does not know", colors({ glow: "#ffffff" }), "does not know: glow."],
    ["a colour of three digits", colors({ ink: "#fff" }), 'ink in "colors" is not a colour.'],
    ["a colour with a name", colors({ ink: "white" }), 'ink in "colors" is not a colour.'],
    ["a colour that is a number", colors({ ink: 16777215 }), "is not a colour."],
    ["a see-through colour", colors({ ink: "#ffffff80" }), "is not a colour."],
    [
      "a style in place of a colour",
      colors({ ink: "#ffffff;background:url(https://example.test/)" }),
      'ink in "colors" is not a colour.',
    ],
    ["a function of a style", colors({ accent: "var(--mirno-ink)" }), "is not a colour."],
    [
      "a colour of SQL it does not know",
      text((file) => ({ ...file, syntax: { keyword: "#78ddc4", function: "#78ddc4" } })),
      `"syntax" has a colour that Mirno does not know: function.`,
    ],
    [
      "a prototype among the colours",
      colors({}).replace(`"canvas"`, `"__proto__":"#ffffff","canvas"`),
      "does not know: __proto__.",
    ],
  ])("refuses %s", (_what, file, why) => {
    const said = refusal(file);
    expect(said).not.toBe("");
    expect(said).toContain(why);
  });

  it("refuses a name that is too long, or that hides something", () => {
    const { nameMaxChars } = defaults.themes;
    expect(refusal(text((file) => ({ ...file, name: "n".repeat(nameMaxChars + 1) })))).toContain(
      `longer than ${nameMaxChars} characters`,
    );
    expect(
      "theme" in parseThemeFile(text((file) => ({ ...file, name: "n".repeat(nameMaxChars) }))),
    ).toBe(true);
    for (const name of ["a\u202eb", "a\nb", "a\u0000b"])
      expect(refusal(text((file) => ({ ...file, name })))).toContain("cannot be shown");
  });

  it("keeps markup in a name as the text it is", () => {
    const read = parseThemeFile(
      text((file) => ({ ...file, name: "<img src=x onerror=alert(1)>" })),
    );
    expect("theme" in read && read.theme.name).toBe("<img src=x onerror=alert(1)>");
  });

  it("refuses a file that is too large before it is read", () => {
    const large = text((file) => ({ ...file, name: "n".repeat(defaults.themes.fileMaxBytes) }));
    expect(refusal(large)).toContain("The file is larger than 16 KB.");
  });

  it("refuses colours that cannot be read, and says which", () => {
    const said = refusal(colors({ production: "#5a2a2e", muted: "#3c5054" }));
    expect(said).toContain("muted on canvas has a contrast of");
    expect(said).toMatch(/\d+ more of this kind\.$/);
  });

  it("writes every colour, and nothing but colours", () => {
    const file = themeFile(BUILT_IN_THEMES.find((theme) => theme.syntax) as Theme);
    expect(Object.keys(file)).toEqual(["mirnoTheme", "name", "kind", "colors", "syntax"]);
    expect(Object.keys(file["colors"] as object)).toEqual([...THEME_COLORS]);
  });
});

describe("the properties of a theme", () => {
  it("are its colours, and the colours of SQL it sets", () => {
    const set = themeProperties({ ...MIRNO_DARK, syntax: { string: "#8ddfab" } });
    expect(set["--mirno-canvas"]).toBe("#101e21");
    expect(set["--mirno-syntax-string"]).toBe("#8ddfab");
    expect(set).not.toHaveProperty("--mirno-syntax-keyword");
    expect(Object.keys(set)).toHaveLength(THEME_COLORS.length + 1);
  });
});

describe("the page about themes", () => {
  const page = readFileSync(new URL("../../../docs/themes.md", import.meta.url), "utf8");

  it("has an example that Mirno adds", () => {
    const example = /```json\n([\s\S]*?)```/.exec(page)?.[1] ?? "";
    expect(parseThemeFile(example)).toMatchObject({ theme: { name: "Evening", kind: "dark" } });
  });

  it("names every colour and the limits as they are", () => {
    for (const name of [...THEME_COLORS, ...SYNTAX_COLORS]) expect(page).toContain(`\`${name}\``);
    const { fileMaxBytes, nameMaxChars, customMax, textContrast, boundaryContrast } =
      defaults.themes;
    expect(page).toContain(`at most ${fileMaxBytes / 1024} KB`);
    expect(page).toContain(`Up to ${nameMaxChars} characters`);
    expect(page).toContain(`at most ${customMax} themes`);
    expect(page).toContain(`contrast of ${textContrast}:1 on each ground`);
    expect(page).toContain(`needs ${boundaryContrast}:1 on each`);
  });

  it("quotes a refusal as Mirno words it", () => {
    const said = refusal(colors({ review: "#8a7a3a" }));
    const first = said.slice(0, said.indexOf("Text needs 4.5:1.") + 17);
    expect(first).toMatch(/^review on \w+ has a contrast of [\d.]+:1\. Text needs 4\.5:1\.$/);
    expect(page).toContain(`for example "${first}"`);
  });
});
