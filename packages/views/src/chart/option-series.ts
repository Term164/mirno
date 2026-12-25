import type { EChartsCoreOption } from "echarts/core";
import { baseOption, emphasised, tooltipText, zeroLine, type ChartPalette } from "./palette";
import type { ChartPoint, SeriesModel } from "./series";
import { seriesFill, seriesStyle } from "./style";
import { axisNumber, niceBounds } from "./ticks";

const PERCENT = 100;

function lineType(index: number): "solid" | number[] {
  const { dash } = seriesStyle(index);
  return dash.length > 0 ? [...dash] : "solid";
}

/**
 * The text at the end of each line. Lines that end on the same value would print on top of each
 * other, so the first of them names all of them and the others print nothing.
 */
export function lineEndLabels(
  model: Pick<SeriesModel, "series">,
  multi: boolean,
): Map<number, string | null> {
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

/** Room around a value printed inside a part, and the narrowest plot it has to fit on. */
const PART_LABEL = { charPx: 7, padPx: 12, plotPx: 320 } as const;

/** Whether a value fits inside its part of a stacked bar. One that does not is left to the tooltip. */
export function fitsInside(label: string, value: number, end: number): boolean {
  const width = (value / end) * PART_LABEL.plotPx;
  return label.length * PART_LABEL.charPx + PART_LABEL.padPx <= width;
}

const gap = (point: ChartPoint): number | "-" => (Number.isNaN(point.value) ? "-" : point.value);

/** The same words for every point: where it is, whose it is and its exact value. */
function tooltip(model: SeriesModel, base: { tooltip: object }) {
  return {
    ...base.tooltip,
    formatter: (at: { seriesIndex: number; dataIndex: number }) => {
      const series = model.series[at.seriesIndex];
      const point = series?.points[at.dataIndex];
      if (!series || !point) return "";
      const name = model.series.length > 1 ? [series.name] : [];
      const exact = model.table.rows[at.dataIndex]?.[at.seriesIndex + 1] ?? point.label;
      return tooltipText([point.x, ...name, exact]);
    },
  };
}

const valueAxis = (palette: ChartPalette) => ({
  type: "value",
  axisLabel: { color: palette.muted, formatter: axisNumber },
  splitLine: { lineStyle: { color: palette.rule } },
});

type Extent = { min: number; max: number };

/** The part of the range left free below negative bars. */
const BESIDE_BAR = 0.14;

function bars(model: SeriesModel, palette: ChartPalette, animate: boolean): EChartsCoreOption {
  const base = baseOption(palette, animate);
  const padded = model.hasNegative;
  return {
    ...base,
    tooltip: tooltip(model, base),
    grid: { left: 8, right: 64, top: 8, bottom: 24, containLabel: true },
    xAxis: {
      ...valueAxis(palette),
      // Room for the sign and value printed beyond a negative bar, so it never meets the names.
      min: (v: Extent) => niceBounds(v.min, v.max, BESIDE_BAR).min,
      max: (v: Extent) => niceBounds(v.min, v.max, BESIDE_BAR).max,
      axisLabel: { color: palette.muted, formatter: axisNumber, showMinLabel: !padded },
    },
    yAxis: categories(model, palette),
    series: model.series.map((series, index) => ({
      type: "bar",
      name: series.name,
      barMaxWidth: 22,
      itemStyle: { ...fill(palette, index), borderRadius: 2 },
      label: {
        show: true,
        ...emphasised(palette),
        formatter: (params: { dataIndex: number }) => series.points[params.dataIndex]?.label ?? "",
      },
      data: series.points.map((p) =>
        Number.isNaN(p.value)
          ? { value: "-" }
          : { value: p.value, label: { position: p.value < 0 ? "left" : "right" } },
      ),
      ...(index === 0 ? zeroLine(palette, "xAxis") : {}),
    })),
  };
}

const categories = (model: SeriesModel, palette: ChartPalette) => ({
  type: "category",
  inverse: true,
  data: model.categories,
  axisLine: { show: false, onZero: false },
  axisTick: { show: false },
  axisLabel: { color: palette.ink, width: 140, overflow: "truncate" },
});

function fill(palette: ChartPalette, index: number) {
  const decal = seriesFill(index).decal(palette.surface);
  return { color: palette[seriesStyle(index).colour], ...(decal ? { decal } : {}) };
}

/** Parts of a whole. Categories lie, so their names have room. Time runs from left to right. */
function parts(model: SeriesModel, palette: ChartPalette, animate: boolean): EChartsCoreOption {
  const base = baseOption(palette, animate);
  const share = model.type === "share";
  const upright = model.overTime;
  const wholes = model.categories.map((_, at) =>
    model.series.reduce((sum, one) => sum + (one.points[at]?.value || 0), 0),
  );
  const end = share ? PERCENT : niceBounds(0, Math.max(...wholes)).max;
  const values = {
    ...valueAxis(palette),
    min: 0,
    max: end,
    axisLabel: {
      color: palette.muted,
      formatter: share ? (value: number) => `${value}%` : axisNumber,
    },
  };
  const names = upright
    ? {
        type: "category",
        data: model.categories,
        axisLabel: { color: palette.muted, hideOverlap: true },
        axisLine: { lineStyle: { color: palette.ink } },
        axisTick: { show: false },
      }
    : categories(model, palette);
  return {
    ...base,
    tooltip: tooltip(model, base),
    grid: { left: 8, right: 24, top: 8, bottom: upright ? 8 : 24, containLabel: true },
    xAxis: upright ? names : values,
    yAxis: upright ? values : names,
    series: model.series.map((series, index) => ({
      type: "bar",
      name: series.name,
      stack: "whole",
      barMaxWidth: 24,
      itemStyle: { ...fill(palette, index), borderColor: palette.surface, borderWidth: 1 },
      label: {
        show: !upright,
        ...emphasised(palette),
        // The value stands on the ground of the plot, so a pattern never runs through it.
        backgroundColor: palette.surface,
        borderRadius: 2,
        padding: [1, 4],
        formatter: ({ dataIndex }: { dataIndex: number }) => series.points[dataIndex]?.label ?? "",
      },
      data: series.points.map((point) => ({
        value: gap(point),
        ...(fitsInside(point.label, point.value, end) ? {} : { label: { show: false } }),
      })),
      ...(index === 0 && !upright ? zeroLine(palette, "xAxis") : {}),
    })),
  };
}

const AREA_OPACITY = { alone: 0.12, stacked: 0.35 } as const;

function lines(model: SeriesModel, palette: ChartPalette, animate: boolean): EChartsCoreOption {
  const base = baseOption(palette, animate);
  const multi = model.series.length > 1;
  const area = model.type === "area";
  const stacked = area && multi;
  // Stacked areas end close to each other, so the key above the plot names them instead.
  const endLabels = stacked ? new Map<number, null>() : lineEndLabels(model, multi);
  const named = (index: number) => endLabels.get(index) ?? null;
  return {
    ...base,
    tooltip: tooltip(model, base),
    grid: {
      left: 8,
      right: stacked ? 24 : multi ? 176 : 72,
      top: 24,
      bottom: 8,
      containLabel: true,
    },
    xAxis: {
      type: "category",
      data: model.categories,
      boundaryGap: false,
      axisLabel: { color: palette.muted, hideOverlap: true },
      axisLine: { lineStyle: { color: palette.rule } },
    },
    yAxis: {
      ...valueAxis(palette),
      min: (v: Extent) => niceBounds(v.min, v.max).min,
      max: (v: Extent) => niceBounds(v.min, v.max).max,
    },
    series: model.series.map((series, index) => {
      const { colour, marker } = seriesStyle(index);
      return {
        type: "line",
        name: series.name,
        symbol: marker,
        symbolSize: 8,
        connectNulls: false,
        ...(stacked ? { stack: "whole" } : {}),
        ...(area
          ? { areaStyle: { opacity: stacked ? AREA_OPACITY.stacked : AREA_OPACITY.alone } }
          : {}),
        lineStyle: { width: 2.5, color: palette[colour], type: lineType(index) },
        itemStyle: { color: palette[colour] },
        endLabel: {
          show: named(index) !== null,
          ...emphasised(palette),
          width: 160,
          overflow: "break",
          formatter: () => named(index) ?? "",
        },
        data: series.points.map((p) => (stacked ? p.value || 0 : gap(p))),
        ...(index === 0 ? zeroLine(palette, "yAxis") : {}),
      };
    }),
  };
}

export function seriesOption(
  model: SeriesModel,
  palette: ChartPalette,
  animate: boolean,
): EChartsCoreOption {
  if (model.type === "bar") return bars(model, palette, animate);
  if (model.type === "line" || model.type === "area") return lines(model, palette, animate);
  return parts(model, palette, animate);
}
