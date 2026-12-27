import { readdirSync, readFileSync } from "node:fs";
import { join } from "node:path";
import { defaults } from "@mirno/contracts";
import { describe, expect, it } from "vitest";

const ROOT = join(import.meta.dirname, "../../..");
const PLACES = ["crates", "apps", "packages", "scripts", "tests"];
const NOT_CODE = /^(node_modules|dist|target|generated|schemas|gen|\.vite|\.vitest)$/;
/** These declare every key, so finding one there says nothing. */
const DECLARES = /contracts\/src\/defaults\.rs$|test\/defaults\.test\.ts$/;

/** The source files below a folder. It stays out of the installed packages, which are many. */
function sourceFiles(folder: string): string[] {
  return readdirSync(join(ROOT, folder), { withFileTypes: true }).flatMap((entry) => {
    if (NOT_CODE.test(entry.name)) return [];
    const path = `${folder}/${entry.name}`;
    if (entry.isDirectory()) return sourceFiles(path);
    return /\.(rs|ts|svelte|mjs)$/.test(path) && !DECLARES.test(path) ? [path] : [];
  });
}

const sources = () =>
  PLACES.flatMap(sourceFiles)
    .map((file) => readFileSync(join(ROOT, file), "utf8"))
    .join("\n");

/** The names of all settings. A list or a table of a person's words counts as one setting. */
function names(value: unknown): string[] {
  if (value === null || typeof value !== "object" || Array.isArray(value)) return [];
  return Object.entries(value).flatMap(([name, inner]) => [name, ...names(inner)]);
}

describe("config/defaults.json", () => {
  it("holds nothing that no code reads", () => {
    const words = new Set(sources().match(/\w+/g));
    const snake = (name: string) => name.replace(/[A-Z]/g, (letter) => `_${letter.toLowerCase()}`);
    const unread = names(defaults).filter((name) => !words.has(name) && !words.has(snake(name)));
    expect(unread).toEqual([]);
  });

  it("has every start value between its limits", () => {
    const { grid, map, layout } = defaults;
    expect(grid.minColumnPx).toBeLessThan(grid.defaultColumnPx);
    expect(grid.defaultColumnPx).toBeLessThan(grid.initialMaxColumnPx);
    expect(grid.initialMaxColumnPx).toBeLessThanOrEqual(grid.maxColumnPx);
    expect(map.zoomMin).toBeLessThan(1);
    expect(map.zoomMax).toBeGreaterThan(1);
    expect(layout.collapseRailBelowPx).toBeLessThan(layout.collapseAgentBelowPx);
  });
});
