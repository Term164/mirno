import type { EChartsCoreOption } from "echarts/core";
import type { ChartModel } from "./model";
import { seriesStyle } from "./style";

function lineType(index: number): "solid" | number[] {
  const { dash } = seriesStyle(index);
  return dash.length > 0 ? [...dash] : "solid";
}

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

/**
 * What a second and a third series of bars are marked with besides their colour. The marks are
 * cut out in the colour of the ground, so they show on a light theme and on a dark one.
 */
const patterns = (ground: string) =>
  [
    undefined,
    {
      symbol: "rect",
      dashArrayX: [1, 0],
      dashArrayY: [2, 4],
      rotation: Math.PI / 4,
      color: ground,
    },
    { symbol: "circle", symbolSize: 0.9, dashArrayX: [3, 4], dashArrayY: [3, 4], color: ground },
  ] as const;

const numberFormat = new Intl.NumberFormat("en-US", { maximumFractionDigits: 20 });

function axisNumber(value: number): string {
  const text = numberFormat.format(value);
  return text.startsWith("-") ? `−${text.slice(1)}` : text;
}

/**
 * The text at the end of each line. Lines that end on the same value would print on top of each
 * other, so the first of them names all of them and the others print nothing.
 */
export function lineEndLabels(model: ChartModel, multi: boolean): Map<number, string | null> {
  const labels = new Map<number, string | null>();
  const leaders = new Map<string, number[]>();
  model.series.forEach((series, index) => {
    const last = [...series.points].reverse().find((p) => !Number.isNaN(p.value));
    const text = last?.label ?? "";
    if (!multi) {
      labels.set(index, text);
      return;
    }
    const group = leaders.get(text) ?? [];
    group.push(index);
    leaders.set(text, group);
  });
  for (const [text, group] of leaders) {
    const names = group.map((i) => model.series[i]?.name ?? "").join(", ");
    group.forEach((index, n) => labels.set(index, n === 0 ? `${names} ${text}` : null));
  }
  return labels;
}

const TARGET_TICKS = 5;

/** A step of 1, 2, 2.5 or 5 times a power of ten that gives roughly the wanted tick count. */
function niceStep(range: number): number {
  const rough = range / TARGET_TICKS;
  const power = Math.pow(10, Math.floor(Math.log10(rough)));
  const fraction = rough / power;
  const factor =
    fraction <= 1 ? 1 : fraction <= 2 ? 2 : fraction <= 2.5 ? 2.5 : fraction <= 5 ? 5 : 10;
  return factor * power;
}

/**
 * Axis ends that land on a rounded tick, so a value axis never stops at an odd number such as 19.
 * Zero is always inside the range. `padBelow` leaves room under negative bars for their labels.
 */
export function niceBounds(min: number, max: number, padBelow = 0): { min: number; max: number } {
  const low = Math.min(0, min);
  const high = Math.max(0, max);
  if (high === low) return { min: low, max: low + 1 };
  const step = niceStep(high - low);
  const rounded = (value: number) => Number(value.toFixed(10));
  const floor = (value: number) => rounded(Math.floor(value / step) * step);
  const ceil = (value: number) => rounded(Math.ceil(value / step) * step);
  const padded = low < 0 ? low - (high - low) * padBelow : low;
  return { min: floor(padded), max: ceil(high) };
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
  const colours = (index: number) => palette[seriesStyle(index).colour];
  const multi = model.series.length > 1;
  const marks = patterns(palette.surface);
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
        min: (v: { min: number; max: number }) => niceBounds(v.min, v.max, 0.14).min,
        max: (v: { min: number; max: number }) => niceBounds(v.min, v.max, 0.14).max,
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
          color: colours(index),
          borderRadius: 2,
          ...(marks[index] ? { decal: marks[index] } : {}),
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

  const endLabels = lineEndLabels(model, multi);

  return {
    ...base,
    grid: { left: 8, right: multi ? 176 : 72, top: 24, bottom: 8, containLabel: true },
    xAxis: {
      type: "category",
      data: model.categories,
      boundaryGap: false,
      axisLabel: { color: palette.muted, hideOverlap: true },
      axisLine: { lineStyle: { color: palette.rule } },
    },
    yAxis: {
      type: "value",
      min: (v: { min: number; max: number }) => niceBounds(v.min, v.max).min,
      max: (v: { min: number; max: number }) => niceBounds(v.min, v.max).max,
      axisLabel: { color: palette.muted, formatter: axisNumber },
      splitLine: { lineStyle: { color: palette.rule } },
    },
    series: model.series.map((series, index) => ({
      type: "line",
      name: series.name,
      symbol: seriesStyle(index).marker,
      symbolSize: 8,
      connectNulls: false,
      lineStyle: { width: 2.5, color: colours(index), type: lineType(index) },
      itemStyle: { color: colours(index) },
      endLabel: {
        show: endLabels.get(index) !== null,
        color: palette.ink,
        fontFamily: palette.fontFamily,
        fontWeight: 600,
        width: 160,
        overflow: "break",
        formatter: () => endLabels.get(index) ?? "",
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
