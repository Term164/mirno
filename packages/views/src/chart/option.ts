import type { EChartsCoreOption } from "echarts/core";
import type { ChartModel } from "./model";

export interface ChartPalette {
  ink: string;
  muted: string;
  rule: string;
  surface: string;
  accent: string;
  info: string;
  review: string;
  fontFamily: string;
}

const PATTERNS = [
  undefined,
  {
    symbol: "rect",
    dashArrayX: [1, 0],
    dashArrayY: [2, 4],
    rotation: Math.PI / 4,
    color: "rgba(255,255,255,0.55)",
  },
  {
    symbol: "circle",
    symbolSize: 0.9,
    dashArrayX: [3, 4],
    dashArrayY: [3, 4],
    color: "rgba(255,255,255,0.65)",
  },
] as const;

const MARKERS = ["circle", "diamond", "triangle"] as const;
const DASHES = ["solid", "dashed", "dotted"] as const;

const numberFormat = new Intl.NumberFormat("en-US", { maximumFractionDigits: 20 });

function axisNumber(value: number): string {
  const text = numberFormat.format(value);
  return text.startsWith("-") ? `−${text.slice(1)}` : text;
}

export function chartHeight(model: ChartModel): number {
  if (model.type === "line") return 300;
  return Math.max(140, 56 + model.categories.length * 34 * Math.max(1, model.series.length * 0.7));
}

/** ECharts option for a validated model. Colours come from tokens passed in, never constants. */
export function buildOption(
  model: ChartModel,
  palette: ChartPalette,
  animate: boolean,
): EChartsCoreOption {
  const colours = [palette.accent, palette.info, palette.review];
  const multi = model.series.length > 1;
  const textStyle = { color: palette.ink, fontFamily: palette.fontFamily, fontSize: 12 };
  const animation = animate;
  const base = {
    animation,
    animationDuration: 200,
    animationDurationUpdate: 200,
    textStyle,
    aria: { enabled: true },
    tooltip: {
      trigger: "item",
      confine: true,
      backgroundColor: palette.surface,
      borderColor: palette.rule,
      textStyle: { ...textStyle, fontSize: 12 },
    },
  };

  if (model.type === "bar") {
    const padded = model.series.some((series) => series.points.some((point) => point.value < 0));
    return {
      ...base,
      grid: { left: 8, right: 64, top: 8, bottom: 24, containLabel: true },
      xAxis: {
        type: "value",
        // Room for the sign and value printed beyond a negative bar, so it never meets the names.
        min: (v: { min: number; max: number }) =>
          v.min < 0 ? v.min - (Math.max(0, v.max) - v.min) * 0.14 : 0,
        max: (v: { max: number }) => Math.max(0, v.max),
        axisLabel: { color: palette.muted, formatter: axisNumber, showMinLabel: !padded },
        splitLine: { lineStyle: { color: palette.rule } },
      },
      yAxis: {
        type: "category",
        inverse: true,
        data: model.categories,
        axisLine: { show: false, onZero: false },
        axisTick: { show: false },
        axisLabel: { color: palette.ink, width: 140, overflow: "truncate" },
      },
      series: model.series.map((series, index) => ({
        type: "bar",
        name: series.name,
        barMaxWidth: 22,
        itemStyle: {
          color: colours[index],
          borderRadius: 2,
          ...(PATTERNS[index] ? { decal: PATTERNS[index] } : {}),
        },
        label: {
          show: true,
          color: palette.ink,
          fontFamily: palette.fontFamily,
          fontWeight: 600,
          formatter: (params: { dataIndex: number }) =>
            series.points[params.dataIndex]?.label ?? "",
        },
        data: series.points.map((p) =>
          Number.isNaN(p.value)
            ? { value: "-" }
            : { value: p.value, label: { position: p.value < 0 ? "left" : "right" } },
        ),
        ...(index === 0
          ? {
              markLine: {
                silent: true,
                symbol: "none",
                label: { show: false },
                lineStyle: { color: palette.ink, width: 1.5, type: "solid" },
                data: [{ xAxis: 0 }],
              },
            }
          : {}),
      })),
    };
  }

  return {
    ...base,
    grid: { left: 8, right: multi ? 120 : 72, top: 24, bottom: 8, containLabel: true },
    xAxis: {
      type: "category",
      data: model.categories,
      boundaryGap: false,
      axisLabel: { color: palette.muted, hideOverlap: true },
      axisLine: { lineStyle: { color: palette.rule } },
    },
    yAxis: {
      type: "value",
      min: (v: { min: number }) => Math.min(0, v.min),
      max: (v: { max: number }) => Math.max(0, v.max),
      axisLabel: { color: palette.muted, formatter: axisNumber },
      splitLine: { lineStyle: { color: palette.rule } },
    },
    series: model.series.map((series, index) => ({
      type: "line",
      name: series.name,
      symbol: MARKERS[index],
      symbolSize: 8,
      connectNulls: false,
      lineStyle: { width: 2.5, color: colours[index], type: DASHES[index] },
      itemStyle: { color: colours[index] },
      endLabel: {
        show: true,
        color: palette.ink,
        fontFamily: palette.fontFamily,
        fontWeight: 600,
        formatter: () => {
          const last = [...series.points].reverse().find((p) => !Number.isNaN(p.value));
          return multi ? `${series.name} ${last?.label ?? ""}` : (last?.label ?? "");
        },
      },
      data: series.points.map((p) => (Number.isNaN(p.value) ? "-" : p.value)),
      ...(index === 0
        ? {
            markLine: {
              silent: true,
              symbol: "none",
              label: { show: false },
              lineStyle: { color: palette.ink, width: 1.5, type: "solid" },
              data: [{ yAxis: 0 }],
            },
          }
        : {}),
    })),
  };
}
