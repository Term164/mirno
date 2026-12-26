import type { CatalogTable } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { holds, measureOf, sizesOf } from "./area-size";
import type { Area } from "./areas";

const area = (key: string, count: number, rows: number | null): Area => ({
  key,
  label: key,
  tables: Array.from({ length: count }, () => ({}) as CatalogTable),
  rows,
});

describe("the size of an area", () => {
  it("grows with its rows, in equal steps for ten times as many", () => {
    const sizes = sizesOf([area("a", 1, 999), area("b", 1, 99_999), area("c", 1, 9_999_999)], 0.6);
    expect(sizes.get("a")).toBeCloseTo(0.6);
    expect(sizes.get("b")).toBeCloseTo(0.8);
    expect(sizes.get("c")).toBeCloseTo(1);
  });

  it("does not make much of a small difference", () => {
    const sizes = sizesOf([area("a", 1, 1000), area("b", 1, 1100)], 0.6);
    expect(sizes.get("a")).toBeGreaterThan(0.95);
  });

  it("goes by the tables where no rows are known", () => {
    const areas = [area("a", 4, null), area("b", 40, null)];
    expect(measureOf(areas)).toBe("tables");
    expect(sizesOf(areas, 0.6).get("a")).toBeLessThan(1);
    expect(sizesOf(areas, 0.6).get("b")).toBe(1);
  });

  it("is said in words too", () => {
    expect(holds(area("a", 12, 1_234_567))).toBe("12 tables, ~1.2M rows");
    expect(holds(area("a", 1, null))).toBe("1 table");
    expect(holds(area("a", 2, 0))).toBe("2 tables, ~0 rows");
  });
});
