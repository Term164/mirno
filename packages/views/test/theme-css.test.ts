import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";
import { colorsCss } from "../src/theme/css";

const file = (name: string) => fileURLToPath(new URL(`../src/theme/${name}`, import.meta.url));

describe("the style sheet of the colours", () => {
  // Mirno's own colours are written down once, in mirno.ts. With -u this writes the file.
  it("is what the themes say", async () => {
    await expect(colorsCss()).toMatchFileSnapshot(file("colors.css"));
  });

  it("is the only place in the tokens where a colour of a theme is set", () => {
    const tokens = readFileSync(file("tokens.css"), "utf8").replace(/\/\*[\s\S]*?\*\//g, "");
    expect(tokens).toContain('@import "./colors.css";');
    expect(tokens.match(/#[0-9a-f]{3,8}\b/gi)).toEqual(["#102528"]);
  });
});
