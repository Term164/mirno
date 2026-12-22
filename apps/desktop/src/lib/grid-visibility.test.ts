import { describe, expect, it } from "vitest";
import { showsGrid } from "./grid-visibility";

const result = (status: string, loadedCount: number) => ({ status, rows: { loadedCount } });

describe("showsGrid", () => {
  it("hides the grid while a query runs with no rows", () => {
    expect(showsGrid(result("running", 0))).toBe(false);
  });
  it("hides the grid after a cancel with no rows", () => {
    expect(showsGrid(result("cancelled", 0))).toBe(false);
  });
  it("shows rows that arrived before a cancel or while running", () => {
    expect(showsGrid(result("running", 10))).toBe(true);
    expect(showsGrid(result("cancelled", 10))).toBe(true);
  });
  it("shows a finished result", () => {
    expect(showsGrid(result("ready", 3))).toBe(true);
  });
});
