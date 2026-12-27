import { readFileSync } from "node:fs";
import type { Cell, ChartSpec, ResultColumn } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { buildChartModel, CHART_NEEDS, type ChartBuild, type ChartModel } from "../src/chart/model";
import { buildOption, chartHeight, heatColour, textOn } from "../src/chart/option";
import { fitsInside, lineEndLabels } from "../src/chart/option-series";
import { contrast } from "../src/theme/color";
import type { Hex } from "../src/theme/model";
import { tooltipText, type ChartPalette } from "../src/chart/palette";
import { niceBounds } from "../src/chart/ticks";
import { timeOf } from "../src/chart/scatter";
import { seriesFill, seriesStyle } from "../src/chart/style";

const columns: ResultColumn[] = [
  { id: "c", name: "country", type: "text", databaseType: "text" },
  { id: "p", name: "previous_week", type: "int", databaseType: "integer" },
  { id: "g", name: "gain", type: "int", databaseType: "integer" },
  { id: "w", name: "week", type: "date", databaseType: "date" },
];
const t = (v: string): Cell => ({ t: "text", v, truncated: false, bytes: v.length });
const i = (v: string): Cell => ({ t: "int", v });
const d = (v: string): Cell => ({ t: "date", v });

const bar: ChartSpec = {
  chart: "bar",
  xColumnId: "c",
  yColumnId: "g",
  title: "Signup gain",
  measure: "Absolute change, two weeks in UTC",
};

/** The model of a chart that has to be of one of these kinds. */
function drawn<Type extends ChartModel["type"]>(built: ChartBuild, ...types: Type[]) {
  if (built.kind !== "ok") throw new Error(built.reason);
  if (!(types as string[]).includes(built.model.type)) throw new Error(built.model.type);
  return built.model as Extract<ChartModel, { type: Type }> &
    (Type extends "bar" | "line" | "area" | "stacked" | "share"
      ? Extract<ChartModel, { categories: string[] }>
      : unknown);
}

describe("buildChartModel", () => {
  const rows = [
    [t("Austria"), i("24"), i("-3"), d("2026-12-14")],
    [t("Slovenia"), i("48"), i("19"), d("2026-12-14")],
    [t("Italy"), i("36"), i("5"), d("2026-12-14")],
  ];

  it("sorts bars for categories and signs every value once any is negative", () => {
    const built = { model: drawn(buildChartModel(bar, columns, rows), "bar", "line") };
    expect(built.model.categories).toEqual(["Slovenia", "Italy", "Austria"]);
    expect(built.model.series[0]?.points.map((p) => p.label)).toEqual(["+19", "+5", "−3"]);
    expect(built.model.hasNegative).toBe(true);
    expect(built.model.summary).toContain("Highest Slovenia, +19");
    expect(built.model.summary).toContain("Lowest Austria, −3");
    expect(built.model.table.rows[2]).toEqual(["Austria", "−3"]);
  });

  it("does not add plus signs to plain counts", () => {
    const built = {
      model: drawn(buildChartModel({ ...bar, yColumnId: "p" }, columns, rows), "bar", "line"),
    };
    expect(built.model.series[0]?.points.map((p) => p.label)).toEqual(["48", "36", "24"]);
  });

  it("draws a zero week as zero rather than dropping it", () => {
    const weekly = [
      [t("a"), i("0"), i("0"), d("2026-11-09")],
      [t("b"), i("5"), i("5"), d("2026-11-16")],
    ];
    const built = {
      model: drawn(buildChartModel({ ...bar, yColumnId: "p" }, columns, weekly), "bar", "line"),
    };
    expect(built.model.categories).toContain("a");
    expect(built.model.series[0]?.points.find((p) => p.x === "a")?.value).toBe(0);
  });

  it("orders decimal positions by value, not as text", () => {
    const f = (v: string): Cell => ({ t: "float", v });
    const positions: ResultColumn[] = [
      { id: "x", name: "x", type: "float", databaseType: "real" },
      { id: "y", name: "y", type: "int", databaseType: "integer" },
    ];
    const line: ChartSpec = {
      chart: "line",
      xColumnId: "x",
      yColumnId: "y",
      title: "Curve",
      measure: "y",
    };
    const data = ["10.5", "-2", "1e2", "9.25", "-0.5"].map((x) => [f(x), i("1")]);
    const built = { model: drawn(buildChartModel(line, positions, data), "bar", "line") };
    expect(built.model.table.rows.map(([x]) => Number(x?.replace("\u2212", "-")))).toEqual([
      -2, -0.5, 9.25, 10.5, 100,
    ]);
  });

  it("says when it does not draw every row", () => {
    const some = [[t("Austria"), i("24"), i("3"), d("2026-12-14")]];
    const notes = (options: Parameters<typeof buildChartModel>[3]) => {
      const built = { model: drawn(buildChartModel(bar, columns, some, options), "bar", "line") };
      return built.model.notes;
    };
    expect(notes({ totalRows: 1 })).toEqual([]);
    expect(notes({ totalRows: 12000 })).toEqual(["Only the first 1 of 12,000 rows are drawn."]);
    expect(notes({ truncated: true })).toHaveLength(1);
  });

  it("orders a line by time", () => {
    const line: ChartSpec = {
      chart: "line",
      xColumnId: "w",
      yColumnId: "p",
      title: "Signups",
      measure: "Signups per week",
    };
    const unordered = [
      [t("a"), i("3"), i("0"), d("2026-12-14")],
      [t("a"), i("1"), i("0"), d("2026-11-30")],
      [t("a"), i("2"), i("0"), d("2026-12-07")],
    ];
    const built = { model: drawn(buildChartModel(line, columns, unordered), "bar", "line") };
    expect(built.model.categories).toEqual(["2026-11-30", "2026-12-07", "2026-12-14"]);
  });

  it("describes the highest and lowest value across every series, largest line first", () => {
    const line: ChartSpec = {
      chart: "line",
      xColumnId: "w",
      yColumnId: "p",
      seriesColumnId: "c",
      title: "Signups",
      measure: "Signups per week",
    };
    const data = [
      [t("Austria"), i("26"), i("0"), d("2026-12-07")],
      [t("Slovenia"), i("48"), i("0"), d("2026-12-07")],
      [t("Austria"), i("21"), i("0"), d("2026-12-14")],
      [t("Slovenia"), i("67"), i("0"), d("2026-12-14")],
    ];
    const built = { model: drawn(buildChartModel(line, columns, data), "bar", "line") };
    expect(built.model.summary).toContain("Highest 2026-12-14, Slovenia, 67.");
    expect(built.model.summary).toContain("Lowest 2026-12-14, Austria, 21.");
    expect(built.model.series.map((s) => s.name)).toEqual(["Slovenia", "Austria"]);

    const bars = {
      model: drawn(buildChartModel({ ...line, chart: "bar" }, columns, data), "bar", "line"),
    };
    expect(bars.model.summary).toContain("Highest 2026-12-14, Slovenia, 67.");
  });

  it("refuses with a sentence instead of guessing", () => {
    const refusal = (spec: ChartSpec, data = rows) => {
      const built = buildChartModel(spec, columns, data);
      if (built.kind !== "refused") throw new Error("expected a refusal");
      return built.reason;
    };
    expect(refusal({ ...bar, yColumnId: "c" })).toMatch(/not a number/);
    expect(refusal({ ...bar, chart: "line" })).toMatch(/date or a number/);
    expect(refusal({ ...bar, xColumnId: "missing" })).toMatch(/not in the result/);
    expect(refusal(bar, [])).toMatch(/no rows/);
    expect(refusal(bar, [...rows, [t("Italy"), i("1"), i("1"), d("2026-12-14")]])).toMatch(
      /More than one row/,
    );
    const many = Array.from({ length: 31 }, (_, n) => [
      t(`c${n}`),
      i("1"),
      i("1"),
      d("2026-12-14"),
    ]);
    expect(refusal(bar, many)).toMatch(/up to 30 categories/);
  });

  it("draws up to six lines and tells more apart in the message", () => {
    const line = { ...bar, chart: "line", seriesColumnId: "c", xColumnId: "w" } as const;
    const make = (count: number) =>
      Array.from({ length: count }, (_, n) => [t(`s${n}`), i("1"), i(String(n)), d("2026-12-01")]);
    expect(buildChartModel(line, columns, make(6)).kind).toBe("ok");
    const refused = buildChartModel(line, columns, make(7));
    expect(refused.kind).toBe("refused");
    if (refused.kind === "refused") expect(refused.reason).toMatch(/Line charts show up to 6/);
  });

  it("limits bars to three series", () => {
    const withSeries = { ...bar, seriesColumnId: "c", xColumnId: "w" };
    const data = ["a", "b", "c", "d"].map((s, n) => [
      t(s),
      i("1"),
      i(String(n)),
      d(`2026-12-0${n + 1}`),
    ]);
    const built = buildChartModel(withSeries, columns, data);
    expect(built.kind).toBe("refused");
  });
});

describe("computed columns without a declared type", () => {
  const unknownColumns = [
    { id: "c", name: "country", type: "unknown", databaseType: "", nullable: true },
    { id: "v", name: "absolute_change", type: "unknown", databaseType: "", nullable: true },
  ] as const;
  const spec = { chart: "bar", xColumnId: "c", yColumnId: "v", title: "t", measure: "m" } as const;
  const text = (v: string) => ({ t: "text", v, truncated: false, bytes: v.length }) as const;

  it("reads the type from the values when every value is a number", () => {
    const result = buildChartModel(spec, unknownColumns, [
      [text("A"), { t: "int", v: "5" }],
      [text("B"), { t: "int", v: "-2" }],
    ]);
    expect(result.kind).toBe("ok");
  });

  it("still refuses when the values are mixed", () => {
    const result = buildChartModel(spec, unknownColumns, [
      [text("A"), { t: "int", v: "5" }],
      [text("B"), text("x")],
    ]);
    expect(result.kind).toBe("refused");
  });
});

describe("rounded axis ends", () => {
  it("ends on a rounded number, never an odd one such as 19", () => {
    expect(niceBounds(0, 19)).toEqual({ min: 0, max: 20 });
    expect(niceBounds(3, 47)).toEqual({ min: 0, max: 50 });
    expect(niceBounds(0, 1234)).toEqual({ min: 0, max: 1250 });
    expect(niceBounds(0, 0.37).max).toBe(0.4);
  });

  it("keeps zero in range and rounds a negative end too", () => {
    expect(niceBounds(-3, 19)).toEqual({ min: -5, max: 20 });
    const padded = niceBounds(-3, 19, 0.14);
    expect(padded.min).toBeLessThanOrEqual(-5);
    expect(Number.isInteger(padded.min / 5)).toBe(true);
  });

  it("copes with an empty or flat range", () => {
    expect(niceBounds(0, 0)).toEqual({ min: 0, max: 1 });
    expect(niceBounds(7, 7).max).toBeGreaterThanOrEqual(7);
  });
});

describe("line end labels", () => {
  const model = (values: number[][]) =>
    ({
      series: values.map((points, n) => ({
        name: `s${n}`,
        points: points.map((value) => ({ x: "x", value, label: String(value) })),
      })),
    }) as unknown as Parameters<typeof lineEndLabels>[0];

  it("names lines that end on the same value once", () => {
    const labels = lineEndLabels(
      model([
        [1, 0],
        [2, 0],
        [3, 5],
      ]),
      true,
    );
    expect(labels.get(0)).toBe("s0, s1 0");
    expect(labels.get(1)).toBeNull();
    expect(labels.get(2)).toBe("s2 5");
  });

  it("prints only the value for a single line", () => {
    expect(lineEndLabels(model([[1, 4]]), false).get(0)).toBe("4");
  });
});

describe("series style", () => {
  it("tells the first six lines apart and repeats after that", () => {
    const keys = Array.from({ length: 6 }, (_, i) => JSON.stringify(seriesStyle(i)));
    expect(new Set(keys).size).toBe(6);
    expect(seriesStyle(6)).toEqual(seriesStyle(0));
  });
});

describe("the other kinds of chart", () => {
  const cols: ResultColumn[] = [
    { id: "d", name: "day", type: "text", databaseType: "text" },
    { id: "k", name: "kind", type: "text", databaseType: "text" },
    { id: "n", name: "count", type: "int", databaseType: "integer" },
    { id: "f", name: "score", type: "float", databaseType: "real" },
    { id: "w", name: "week", type: "date", databaseType: "date" },
  ];
  const f = (v: string): Cell => ({ t: "float", v });
  const row = (day: string, kind: string, count: number, score = "1", week = "2026-12-07") => [
    t(day),
    t(kind),
    i(String(count)),
    f(score),
    d(week),
  ];
  const spec = (chart: ChartSpec["chart"], extra: Partial<ChartSpec> = {}): ChartSpec => ({
    chart,
    yColumnId: "n",
    title: "T",
    measure: "M",
    ...extra,
  });
  const why = (built: ChartBuild) => {
    if (built.kind !== "refused") throw new Error("expected a refusal");
    return built.reason;
  };
  const parts = { xColumnId: "d", seriesColumnId: "k" };
  const days = [row("Mon", "web", 30), row("Mon", "app", 10), row("Tue", "web", 5)];

  it("stacks parts, the largest first, and leaves out what is missing", () => {
    const model = drawn(buildChartModel(spec("stacked", parts), cols, days), "stacked");
    expect(model.categories).toEqual(["Mon", "Tue"]);
    expect(model.series.map((one) => one.name)).toEqual(["web", "app"]);
    expect(model.series[1]?.points[1]?.value).toBeNaN();
  });

  it("works out shares of each whole, and keeps the values in the table", () => {
    const model = drawn(buildChartModel(spec("share", parts), cols, days), "share");
    expect(model.series[0]?.points.map((p) => p.label)).toEqual(["75.0%", "100.0%"]);
    expect(model.table.rows).toEqual([
      ["Mon", "75.0% (30)", "25.0% (10)"],
      ["Tue", "100.0% (5)", ""],
    ]);
  });

  it("does not add up what is negative, and says which columns it needs", () => {
    const below = [...days, row("Tue", "app", -4)];
    expect(why(buildChartModel(spec("share", parts), cols, below))).toMatch(/negative/);
    expect(why(buildChartModel(spec("share", { xColumnId: "d" }), cols, days))).toMatch(
      /not in the result/,
    );
  });

  it("fills an area, and says when a stack has a hole", () => {
    const weeks = [
      row("", "web", 3, "1", "2026-12-07"),
      row("", "app", 2, "1", "2026-12-07"),
      row("", "web", 4, "1", "2026-12-14"),
    ];
    const area = spec("area", { xColumnId: "w", seriesColumnId: "k" });
    const model = drawn(buildChartModel(area, cols, weeks), "area");
    expect(model.notes).toEqual([
      "Where a value is missing, the stack is drawn as if it were zero.",
    ]);
    expect(why(buildChartModel({ ...area, xColumnId: "d" }, cols, days))).toMatch(/An area needs/);
  });

  it("counts values in bars with round borders", () => {
    const values = [1, 3, 9, 10, 11, 19, 20, 47].map((n) => row("", "", n));
    const model = drawn(buildChartModel(spec("histogram"), cols, values), "histogram");
    expect(model.bins.reduce((sum, bin) => sum + bin.count, 0)).toBe(values.length);
    expect(model.bins[0]).toMatchObject({ from: 0, label: "0 to 20", count: 6 });
    expect(model.bins.at(-1)).toMatchObject({ from: 40, to: 60, count: 1 });
  });

  it("copes with values that are all the same, tiny, or too far apart", () => {
    const of = (...scores: string[]) =>
      buildChartModel(
        spec("histogram", { yColumnId: "f" }),
        cols,
        scores.map((score) => row("", "", 1, score)),
      );
    expect(drawn(of("7", "7"), "histogram").bins).toHaveLength(1);
    const tiny = drawn(of("0.0000001", "0.0000003", "0.0000004"), "histogram");
    expect(tiny.bins.reduce((sum, bin) => sum + bin.count, 0)).toBe(3);
    expect(why(of("-1e308", "1e308"))).toMatch(/too far apart/);
  });

  it("puts a dot for each row, dates in UTC", () => {
    const some = [row("", "web", 5, "0.5"), row("", "app", 7, "1.5"), row("", "app", 8, "1.5")];
    const against = spec("scatter", { xColumnId: "f", seriesColumnId: "k" });
    const model = drawn(buildChartModel(against, cols, some), "scatter");
    expect(model.groups.map((g) => [g.name, g.points.length])).toEqual([
      ["web", 1],
      ["app", 2],
    ]);
    expect(why(buildChartModel({ ...against, xColumnId: "d" }, cols, some))).toMatch(/both axes/);
    expect(timeOf("2026-12-14")).toBe(Date.UTC(2026, 11, 14));
    expect(timeOf("2026-12-14 08:30:00")).toBe(Date.UTC(2026, 11, 14, 8, 30));
    expect(timeOf("2026-12-14T08:30:00+01:00")).toBe(Date.UTC(2026, 11, 14, 7, 30));
  });

  it("shades each pair, with words in the order of the query", () => {
    const map = spec("heatmap", parts);
    const model = drawn(buildChartModel(map, cols, days), "heatmap");
    expect(model.columns).toEqual(["Mon", "Tue"]);
    expect(model.notes).toContain("An empty field has no row in the result.");
    expect(model.table.rows).toEqual([
      ["web", "30", "5"],
      ["app", "10", ""],
    ]);
    expect(why(buildChartModel(map, cols, [...days, ...days]))).toMatch(/More than one row/);
  });

  it("shows one number exactly, and only from one row", () => {
    const one = [[t(""), t(""), i("12345678901234567890"), f("1"), d("2026-12-07")]];
    expect(drawn(buildChartModel(spec("number"), cols, one), "number").value).toBe(
      "12,345,678,901,234,567,890",
    );
    const long = [[t(""), t(""), i("1"), f("-1234567.12345"), d("2026-12-07")]];
    const score = buildChartModel(spec("number", { yColumnId: "f" }), cols, long);
    expect(drawn(score, "number").value).toBe("−1,234,567.12345");
    expect(why(buildChartModel(spec("number"), cols, days))).toMatch(/one row/);
  });

  it("gives every kind that is drawn an option and a height", () => {
    const palette: ChartPalette = {
      ink: "#142f33",
      muted: "#4d6164",
      rule: "#d5dbd5",
      surface: "#fffefa",
      accent: "#00665d",
      info: "#315d9d",
      review: "#835205",
      fontFamily: "sans-serif",
    };
    const kinds: ChartSpec[] = [
      spec("stacked", parts),
      spec("share", parts),
      spec("histogram"),
      spec("heatmap", parts),
      spec("scatter", { xColumnId: "f" }),
    ];
    for (const kind of kinds) {
      const built = buildChartModel(kind, cols, days);
      if (built.kind !== "ok" || built.model.type === "number") throw new Error(kind.chart);
      expect(buildOption(built.model, palette, false)).toHaveProperty("series");
      expect(chartHeight(built.model)).toBeGreaterThan(100);
    }
    expect(heatColour({ low: 0, high: 10 }, 10, palette)).toBe(palette.accent);
    expect(heatColour({ low: -10, high: 10 }, -10, palette)).toBe(palette.review);
    for (let value = -10; value <= 10; value += 1) {
      const fill = heatColour({ low: -10, high: 10 }, value, palette);
      expect(contrast(textOn(fill, palette) as Hex, fill as Hex)).toBeGreaterThanOrEqual(4.5);
    }
  });
});

describe("the words in a drawing", () => {
  it("never take a value for markup", () => {
    expect(tooltipText(["<img src=x onerror=alert(1)>", "a & b"])).toBe(
      "&#60;img src=x onerror=alert(1)&#62;<br>a &#38; b",
    );
  });

  it("print a value inside a part only where it fits", () => {
    expect(fitsInside("75.0%", 75, 100)).toBe(true);
    expect(fitsInside("4.0%", 4, 100)).toBe(false);
  });

  it("mark four parts in four ways", () => {
    expect(new Set([0, 1, 2, 3].map((at) => seriesFill(at).swatch)).size).toBe(4);
  });
});

describe("the columns a kind of chart needs", () => {
  it("are the ones that the service asks for", () => {
    const file = new URL("../../../tests/shared/chart-needs.json", import.meta.url);
    expect(CHART_NEEDS).toEqual(JSON.parse(readFileSync(file, "utf8")));
  });
});
