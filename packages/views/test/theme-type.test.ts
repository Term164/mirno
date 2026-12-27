import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { defaults } from "@mirno/contracts";
import { describe, expect, it } from "vitest";

const sheet = (name: string) =>
  readFileSync(fileURLToPath(new URL(`../src/theme/${name}`, import.meta.url)), "utf8");
const token = (name: string) =>
  new RegExp(`--mirno-${name}: ([^;]+);`).exec(sheet("tokens.css"))?.[1];

describe("the type of code in the style sheet", () => {
  it("has the size and the line height that the settings start with", () => {
    const { sizePx, sizesPx, lineHeight } = defaults.codeFont;
    expect(sizesPx).toContain(sizePx);
    expect(token("text-code")).toBe(`${sizePx}px`);
    expect(token("leading-code")).toBe(`${Math.round(sizePx * lineHeight)}px`);
  });

  it("names a font that comes with Mirno, upright and slanted", () => {
    expect(token("font-jetbrains")).toMatch(/^"JetBrains Mono Variable"/);
    expect(token("font-mono")).toBe("var(--mirno-font-jetbrains)");
    for (const file of ["wght.css", "wght-italic.css"])
      expect(sheet("fonts.css")).toContain(
        `@import "@fontsource-variable/jetbrains-mono/${file}";`,
      );
  });
});
