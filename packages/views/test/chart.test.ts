import type { Cell, ChartSpec, ResultColumn } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { buildChartModel } from "../src/chart/model";
import { lineEndLabels, niceBounds } from "../src/chart/option";
import { seriesStyle } from "../src/chart/style";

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

describe("buildChartModel", () => {
  const rows = [
    [t("Austria"), i("24"), i("-3"), d("2026-12-14")],
    [t("Slovenia"), i("48"), i("19"), d("2026-12-14")],
    [t("Italy"), i("36"), i("5"), d("2026-12-14")],
  ];

  it("sorts bars for categories and signs every value once any is negative", () => {
    const built = buildChartModel(bar, columns, rows);
    if (built.kind !== "ok") throw new Error(built.reason);
    expect(built.model.categories).toEqual(["Slovenia", "Italy", "Austria"]);
    expect(built.model.series[0]?.points.map((p) => p.label)).toEqual(["+19", "+5", "−3"]);
    expect(built.model.hasNegative).toBe(true);
    expect(built.model.summary).toContain("Highest Slovenia, +19");
    expect(built.model.summary).toContain("Lowest Austria, −3");
    expect(built.model.table.rows[2]).toEqual(["Austria", "−3"]);
  });

  it("does not add plus signs to plain counts", () => {
    const built = buildChartModel({ ...bar, yColumnId: "p" }, columns, rows);
    if (built.kind !== "ok") throw new Error(built.reason);
    expect(built.model.series[0]?.points.map((p) => p.label)).toEqual(["48", "36", "24"]);
  });

  it("draws a zero week as zero rather than dropping it", () => {
    const weekly = [
      [t("a"), i("0"), i("0"), d("2026-11-09")],
      [t("b"), i("5"), i("5"), d("2026-11-16")],
    ];
    const built = buildChartModel({ ...bar, yColumnId: "p" }, columns, weekly);
    if (built.kind !== "ok") throw new Error(built.reason);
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
    const built = buildChartModel(line, positions, data);
    if (built.kind !== "ok") throw new Error(built.reason);
    expect(built.model.table.rows.map(([x]) => Number(x?.replace("\u2212", "-")))).toEqual([
      -2, -0.5, 9.25, 10.5, 100,
    ]);
  });

  it("says when it does not draw every row", () => {
    const some = [[t("Austria"), i("24"), i("3"), d("2026-12-14")]];
    const notes = (options: Parameters<typeof buildChartModel>[3]) => {
      const built = buildChartModel(bar, columns, some, options);
      if (built.kind !== "ok") throw new Error(built.reason);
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
    const built = buildChartModel(line, columns, unordered);
    if (built.kind !== "ok") throw new Error(built.reason);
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
    const built = buildChartModel(line, columns, data);
    if (built.kind !== "ok") throw new Error(built.reason);
    expect(built.model.summary).toContain("Highest 2026-12-14, Slovenia, 67.");
    expect(built.model.summary).toContain("Lowest 2026-12-14, Austria, 21.");
    expect(built.model.series.map((s) => s.name)).toEqual(["Slovenia", "Austria"]);

    const bars = buildChartModel({ ...line, chart: "bar" }, columns, data);
    if (bars.kind !== "ok") throw new Error(bars.reason);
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
