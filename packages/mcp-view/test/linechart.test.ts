import type { SeriesModel } from "@mirno/views/plain";
import { describe, expect, it } from "vitest";
import { layoutLines, markerPath } from "../src/linechart";

function model(series: [string, (number | null)[]][], categories: string[]): SeriesModel {
  return {
    type: "line",
    title: "t",
    measure: "m",
    xName: "x",
    yName: "y",
    categories,
    overTime: true,
    series: series.map(([name, values]) => ({
      name,
      points: values.map((value, i) => ({
        x: categories[i] ?? "",
        value: value ?? Number.NaN,
        label: String(value),
      })),
    })),
    hasNegative: false,
    summary: "s",
    notes: [],
    table: { headers: [], rows: [] },
  };
}

const days = ["2026-10-01", "2026-10-02", "2026-10-03", "2026-10-04"];

describe("layoutLines", () => {
  it("names lines at their ends only when there is room", () => {
    const wide = layoutLines(model([["a", [1, 2, 3, 4]]], days), 600);
    const narrow = layoutLines(model([["a", [1, 2, 3, 4]]], days), 320);
    expect(wide.direct).toBe(true);
    expect(narrow.direct).toBe(false);
    expect(wide.plotW).toBeLessThan(600);
    expect(narrow.endLabels).toHaveLength(1);
  });

  it("breaks the path where a value is missing", () => {
    const { lines } = layoutLines(model([["a", [1, null, 3, 4]]], days), 600);
    expect(lines[0]?.path.match(/M/g)).toHaveLength(2);
    expect(lines[0]?.points.map((p) => p.index)).toEqual([0, 2, 3]);
  });

  it("puts a higher value higher on the page and zero inside the axis", () => {
    const { lines, axis } = layoutLines(model([["a", [1, 9, 3, 4]]], days), 600);
    const points = lines[0]?.points ?? [];
    expect(points[1]?.y).toBeLessThan(points[0]?.y ?? 0);
    expect(axis.low).toBeLessThanOrEqual(0);
  });

  it("pushes end labels that would overlap apart", () => {
    const { endLabels } = layoutLines(
      model(
        [
          ["a", [1, 2, 3, 4]],
          ["b", [1, 2, 3, 4.01]],
        ],
        days,
      ),
      600,
    );
    expect(endLabels).toHaveLength(2);
    expect((endLabels[1]?.y ?? 0) - (endLabels[0]?.y ?? 0)).toBeGreaterThanOrEqual(14);
  });

  it("labels every category it can fit and escapes the names", () => {
    const { xLabels, lines } = layoutLines(model([["a\u202eb", [1, 2, 3, 4]]], days), 600);
    expect(xLabels).toHaveLength(4);
    expect(lines[0]?.name).toBe("a\\u{202e}b");
  });

  it("centres a single point", () => {
    const { lines, plotW } = layoutLines(model([["a", [5]]], ["2026-10-01"]), 600);
    expect(lines[0]?.points[0]?.x).toBe(48 + plotW / 2);
  });
});

describe("markerPath", () => {
  it("draws a different shape for each marker", () => {
    const shapes = ["circle", "diamond", "triangle", "rect", "pin"] as const;
    expect(new Set(shapes.map((s) => markerPath(s, 10, 10))).size).toBe(shapes.length);
  });
});
