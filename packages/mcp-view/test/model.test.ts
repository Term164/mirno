import { describe, expect, it } from "vitest";
import { buildChart, describeChart, niceMax } from "../src/chart";
import { describeCell, inert, shortDate, signed, targetText } from "../src/format";
import { parseToolResult, type ViewResult } from "../src/model";

const columns = [
  { id: "country", name: "country", type: "text" },
  { id: "change", name: "absolute_change", type: "int" },
];

function envelope(overrides: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    schema: "mirno.result/1",
    sample: true,
    title: "Signups",
    target: {
      name: "Production",
      project: "Lumen",
      environment: "production",
      permission: "readOnly",
    },
    sql: "SELECT 1",
    params: [],
    note: null,
    executedAt: "2026-12-22T09:00:00Z",
    columns,
    rowCount: 3,
    truncated: false,
    chart: {
      chart: "bar",
      xColumnId: "country",
      yColumnId: "change",
      title: "Change",
      measure: "Absolute change",
    },
    view: "chart",
    ...overrides,
  };
}

function text(v: string) {
  return { t: "text", v, truncated: false, bytes: v.length };
}

const rows = [
  [text("Slovenia"), { t: "int", v: "19" }],
  [text("Italy"), { t: "int", v: "5" }],
  [text("Austria"), { t: "int", v: "-3" }],
];

function result(structuredContent: unknown = envelope(), meta: unknown = { "mirno/rows": rows }) {
  return { content: [{ type: "text", text: "summary" }], structuredContent, _meta: meta };
}

function parsed(value: unknown): ViewResult {
  const out = parseToolResult(value);
  if (out.kind !== "result") throw new Error(`expected a result, got ${out.kind}`);
  return out.result;
}

describe("parseToolResult", () => {
  it("reads a valid result", () => {
    const r = parsed(result());
    expect(r.title).toBe("Signups");
    expect(r.rows).toHaveLength(3);
    expect(r.preferred).toBe("chart");
    expect(r.target.project).toBe("Lumen");
    expect(r.chart?.chart).toBe("bar");
  });

  it("turns a tool error into an error state with its code", () => {
    const out = parseToolResult({
      isError: true,
      content: [{ type: "text", text: "Mirno is not running." }],
      structuredContent: {
        error: { code: "APP_NOT_RUNNING", message: "Mirno is not running. Open Mirno." },
      },
    });
    expect(out).toEqual({
      kind: "error",
      message: "Mirno is not running. Open Mirno.",
      code: "APP_NOT_RUNNING",
    });
  });

  it("falls back to the text of an error without structured content", () => {
    const out = parseToolResult({ isError: true, content: [{ type: "text", text: "Nope." }] });
    expect(out).toEqual({ kind: "error", message: "Nope.", code: null });
  });

  it.each([
    ["a missing envelope", { content: [], _meta: { "mirno/rows": rows } }],
    ["another schema", result(envelope({ schema: "other/1" }))],
    ["rows missing", { content: [], structuredContent: envelope() }],
    ["a row of the wrong width", result(envelope(), { "mirno/rows": [[text("x")]] })],
    [
      "a cell that is not a cell",
      result(envelope(), { "mirno/rows": [[text("x"), { t: "int" }]] }),
    ],
    [
      "an unknown environment",
      result(envelope({ target: { name: "x", environment: "staging", permission: "readOnly" } })),
    ],
    ["duplicate column ids", result(envelope({ columns: [columns[0], columns[0]] }))],
    ["params of the wrong shape", result(envelope({ params: "nope" }))],
    ["not an object at all", "result"],
  ])("refuses %s", (_name, value) => {
    expect(parseToolResult(value).kind).toBe("unsupported");
  });

  it("drops a chart that names a missing column and shows the table", () => {
    const r = parsed(
      result(
        envelope({
          chart: { chart: "bar", xColumnId: "nope", yColumnId: "change", title: "t", measure: "m" },
        }),
      ),
    );
    expect(r.chart).toBeNull();
    expect(r.preferred).toBe("table");
  });

  it("drops a chart whose value column is text", () => {
    const r = parsed(
      result(
        envelope({
          chart: {
            chart: "bar",
            xColumnId: "change",
            yColumnId: "country",
            title: "t",
            measure: "m",
          },
        }),
      ),
    );
    expect(r.chart).toBeNull();
  });

  it("never reports fewer rows than it holds", () => {
    expect(parsed(result(envelope({ rowCount: 1 }))).rowCount).toBe(3);
    expect(parsed(result(envelope({ rowCount: 500 }))).rowCount).toBe(500);
  });
});

describe("charts", () => {
  it("sorts bars from the largest and keeps the zero baseline", () => {
    const model = buildChart(parsed(result()));
    expect(model?.kind).toBe("bar");
    if (model?.kind !== "bar") return;
    expect(model.data.map((d) => d.label)).toEqual(["Slovenia", "Italy", "Austria"]);
    expect(model.min).toBe(-3);
    expect(model.max).toBe(19);
  });

  it("builds one series per country and leaves a gap where a row is missing", () => {
    const lineRows = [
      [{ t: "date", v: "2026-11-09" }, text("Italy"), { t: "int", v: "4" }],
      [{ t: "date", v: "2026-11-16" }, text("Italy"), { t: "int", v: "0" }],
      [{ t: "date", v: "2026-11-09" }, text("Austria"), { t: "int", v: "2" }],
    ];
    const r = parsed(
      result(
        envelope({
          columns: [
            { id: "w", name: "week_start", type: "date" },
            { id: "c", name: "country", type: "text" },
            { id: "s", name: "signups", type: "int" },
          ],
          chart: {
            chart: "line",
            xColumnId: "w",
            yColumnId: "s",
            seriesColumnId: "c",
            title: "Weekly",
            measure: "Per week",
          },
          rowCount: 3,
        }),
        { "mirno/rows": lineRows },
      ),
    );
    const model = buildChart(r);
    if (model?.kind !== "line") throw new Error("expected a line chart");
    expect(model.labels).toEqual(["2026-11-09", "2026-11-16"]);
    expect(model.series.find((s) => s.name === "Italy")?.values).toEqual([4, 0]);
    expect(model.series.find((s) => s.name === "Austria")?.values).toEqual([2, null]);
    expect(model.max).toBe(5);
    expect(describeChart(model, "Weekly", "Per week")).toContain(
      "Line chart, 2 series: Italy, Austria",
    );
  });

  it("chooses readable axis maxima", () => {
    expect([niceMax(0), niceMax(3), niceMax(67), niceMax(101), niceMax(4200)]).toEqual([
      1, 5, 100, 200, 5000,
    ]);
  });
});

describe("display text", () => {
  it("shows control and bidirectional characters as escapes", () => {
    expect(inert("a\u202eb")).toBe("a\\u{202e}b");
    expect(inert("tab\there")).toBe("tab\there");
    expect(inert("bell\u0007")).toBe("bell\\u{7}");
    expect(inert("<script>x</script>")).toBe("<script>x</script>");
    expect(inert("\u{1f30a} Žiga 日本語")).toBe("\u{1f30a} Žiga 日本語");
  });

  it("tells NULL from an empty string", () => {
    const column = { id: "a", name: "name", type: "text" as const };
    expect(describeCell({ t: "null" }, column).kind).toBe("null");
    expect(describeCell({ t: "text", v: "", truncated: false, bytes: 0 }, column).kind).toBe(
      "empty",
    );
    expect(
      describeCell({ t: "text", v: "x", truncated: true, bytes: 9000 }, column).truncated,
    ).toBe(true);
  });

  it("right-aligns quantities and left-aligns identifiers", () => {
    const quantity = { id: "q", name: "signups", type: "int" as const };
    const identifier = { id: "i", name: "account_id", type: "int" as const };
    expect(describeCell({ t: "int", v: "5" }, quantity).numeric).toBe(true);
    expect(describeCell({ t: "int", v: "5" }, identifier).numeric).toBe(false);
  });

  it("formats signs with a real minus and dates in UTC", () => {
    expect(signed(19)).toBe("+19");
    expect(signed(-3)).toBe("\u22123");
    expect(signed(0)).toBe("0");
    expect(shortDate("2026-10-26", "en-GB")).toBe("26 Oct");
    expect(shortDate("not a date", undefined)).toBe("not a date");
  });

  it("writes the target as environment and permission", () => {
    const base = {
      name: "Production",
      project: null,
      environment: "production",
      permission: "readOnly",
      detail: null,
    } as const;
    expect(targetText(base)).toBe("Production \u00b7 Read only");
    expect(targetText({ ...base, environment: "productionDump", detail: "18 Dec snapshot" })).toBe(
      "Production dump \u00b7 18 Dec snapshot",
    );
    expect(targetText({ ...base, environment: "unclassified", permission: "restricted" })).toBe(
      "Unknown \u00b7 Restricted",
    );
  });
});

describe("closed lists", () => {
  const targetWith = (change: Record<string, unknown>) =>
    result(
      envelope({
        target: {
          name: "Production",
          project: null,
          environment: "production",
          permission: "readOnly",
          ...change,
        },
      }),
    );

  it("accepts every environment and permission", () => {
    for (const environment of ["local", "sandbox", "productionDump", "production", "unclassified"])
      expect(parseToolResult(targetWith({ environment })).kind).toBe("result");
    for (const permission of ["readOnly", "reviewChanges", "restricted"])
      expect(parseToolResult(targetWith({ permission })).kind).toBe("result");
  });

  it("refuses names that only exist on every object", () => {
    expect(parseToolResult(targetWith({ environment: "toString" })).kind).toBe("unsupported");
    expect(parseToolResult(targetWith({ permission: "constructor" })).kind).toBe("unsupported");
  });
});
