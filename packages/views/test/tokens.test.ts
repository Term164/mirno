import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

const css = readFileSync(
  fileURLToPath(new URL("../src/theme/tokens.css", import.meta.url)),
  "utf8",
).replace(/\/\*[\s\S]*?\*\//g, "");

/** The custom properties set by the rule whose selector list is exactly `selector`. */
function declarationsOf(selector: string): Map<string, string> {
  const start = css.indexOf(selector);
  expect(start, `no rule for ${selector}`).toBeGreaterThanOrEqual(0);
  const open = css.indexOf("{", start);
  const close = css.indexOf("}", open);
  const found = new Map<string, string>();
  for (const line of css.slice(open + 1, close).split(";")) {
    const [name, ...value] = line.split(":");
    if (name?.trim().startsWith("--mirno-"))
      found.set(name.trim(), value.join(":").trim().replace(/\s+/g, " "));
  }
  return found;
}

describe("theme tokens", () => {
  const light = declarationsOf(':root,\n[data-theme="light"]');
  // Written twice because plain CSS cannot share one list between a media query and a selector.
  const followsSystem = declarationsOf(':root:not([data-theme="light"])');
  const chosen = declarationsOf(':root[data-theme="dark"],\n[data-theme="dark"]');

  it("has a dark value for every colour that light sets", () => {
    expect([...chosen.keys()].sort()).toEqual([...light.keys()].sort());
  });

  it("gives the dark palette chosen by the person the same values as the one that follows the system", () => {
    expect(followsSystem).toEqual(chosen);
  });
});
