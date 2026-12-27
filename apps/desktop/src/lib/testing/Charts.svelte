<script lang="ts">
  import type { Cell, ChartSpec, ChartType, ColumnType, ResultColumn } from "@mirno/contracts";
  import { ResultChart } from "@mirno/views";
  import "../../app.css";

  /** Every kind of chart that no other scene has, with made-up numbers. */
  const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
  const PLANS = ["Free", "Team", "Business", "Trial"];
  const HOURS = Array.from({ length: 12 }, (_, at) => `${String(at * 2).padStart(2, "0")}:00`);
  const COUNTRIES = ["Slovenia", "Italy", "Austria", "Croatia", "Spain"];
  const WEEKS = Array.from({ length: 8 }, (_, at) =>
    new Date(Date.UTC(2026, 9, 26 + at * 7)).toISOString().slice(0, 10),
  );

  const text = (v: string): Cell => ({ t: "text", v, truncated: false, bytes: v.length });
  const date = (v: string): Cell => ({ t: "date", v });
  const int = (v: number): Cell => ({ t: "int", v: String(Math.round(v)) });
  /** Uneven and always the same. */
  const wave = (a: number, b = 0) => (Math.sin(a * 12.9898 + b * 78.233) + 1) / 2;
  const pairs = <A, B>(as: readonly A[], bs: readonly B[]) =>
    as.flatMap((a, i) => bs.map((b, j) => [a, b, i, j] as const));

  const columns = (x: ColumnType, series: ColumnType, names: [string, string, string]) =>
    ([x, series, "int"] as const).map((type, at): ResultColumn => ({
      id: ["x", "s", "y"][at] ?? "",
      name: names[at] ?? "",
      type,
      databaseType: type,
    }));

  interface Example {
    chart: ChartSpec;
    columns: ResultColumn[];
    rows: Cell[][];
  }
  const example = (
    chart: ChartType,
    [title, measure]: [string, string],
    shape: ResultColumn[],
    rows: Cell[][],
    uses: { x?: boolean; series?: boolean } = { x: true, series: true },
  ): Example => ({
    chart: {
      chart,
      title,
      measure,
      yColumnId: "y",
      ...(uses.x ? { xColumnId: "x" } : {}),
      ...(uses.series ? { seriesColumnId: "s" } : {}),
    },
    columns: shape,
    rows,
  });

  const byCountry = pairs(COUNTRIES, PLANS).map(([country, plan, i, j]) => [
    text(country),
    text(plan),
    int(((40 + 60 * wave(i, j)) * (4 - j)) / (i + 1)),
  ]);
  const byWeek = pairs(WEEKS, PLANS.slice(0, 3)).map(([week, plan, i, j]) => [
    date(week),
    text(plan),
    int((20 + i * 4 + 14 * wave(i, j)) * (3 - j)),
  ]);
  const plans = columns("text", "text", ["country", "plan", "accounts"]);
  const weeks = columns("date", "text", ["week_start", "plan", "signups"]);
  const sizes = columns("int", "text", ["seats", "plan", "queries"]);

  const EXAMPLES: Example[] = [
    example(
      "number",
      ["Accounts", "Accounts that signed in this week, UTC"],
      plans,
      [[text(""), text(""), int(12_480)]],
      {},
    ),
    example("stacked", ["Accounts by country and plan", "Accounts today"], plans, byCountry),
    example("share", ["Plans in each country", "Share of accounts today"], plans, byCountry),
    example("stacked", ["Signups by plan", "Signups per week, UTC"], weeks, byWeek),
    example("area", ["Signups over time", "Signups per week, UTC"], weeks, byWeek),
    example(
      "area",
      ["Signups to Free", "Signups per week, UTC"],
      weeks,
      byWeek.filter((_, at) => at % 3 === 0),
      { x: true },
    ),
    example(
      "scatter",
      ["Queries against seats", "Queries this week, one dot for each account"],
      sizes,
      Array.from({ length: 90 }, (_, at) => {
        const seats = 2 + 48 * wave(at, 1);
        return [int(seats), text(PLANS[at % 3] ?? ""), int(seats * (4 + 9 * wave(at, 2)))];
      }),
    ),
    example(
      "histogram",
      ["How long queries take", "Milliseconds, one value for each query"],
      columns("int", "text", ["id", "plan", "duration_ms"]),
      Array.from({ length: 220 }, (_, at) => [
        int(at),
        text(""),
        int(20 + 900 * wave(at, 3) ** 3 * wave(at, 4)),
      ]),
      {},
    ),
    example(
      "heatmap",
      ["When people run queries", "Queries, four weeks, UTC"],
      columns("text", "text", ["hour", "weekday", "queries"]),
      pairs(DAYS, HOURS)
        .filter(([, , i, j]) => !(i === 6 && j < 3))
        .map(([day, hour, i, j]) => [
          text(hour),
          text(day),
          int((i > 4 ? 30 : 160) * Math.sin((Math.PI * j) / 11) ** 2 + 12 * wave(i, j)),
        ]),
    ),
    example(
      "heatmap",
      ["Change by country and plan", "Accounts gained or lost this week"],
      plans,
      pairs(COUNTRIES, PLANS).map(([country, plan, i, j]) => [
        text(country),
        text(plan),
        int(40 * wave(i, j + 5) - 18),
      ]),
    ),
  ];
</script>

<main class="mirno-view page">
  {#each EXAMPLES as { chart, columns: shape, rows } (chart.title)}
    <section aria-label={chart.title}><ResultChart {chart} columns={shape} {rows} /></section>
  {/each}
</main>

<style>
  .page {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(min(100%, 480px), 1fr));
    gap: 32px;
    align-items: start;
    padding: 24px;
  }
  section {
    min-width: 0;
  }
</style>
