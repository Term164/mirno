import type { Cell, ChartSpec, ResultColumn } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { buildChartModel } from "../src/chart/model";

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

  it("limits to three series", () => {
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
