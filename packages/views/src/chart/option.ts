import { defaults } from "@mirno/contracts";
import type { EChartsCoreOption } from "echarts/core";
import { contrast, mix, HEX } from "../theme/color";
import type { Hex } from "../theme/model";
import type { ChartModel, HeatmapModel, HistogramModel, NumberModel, ScatterModel } from "./model";
import { seriesOption } from "./option-series";
import { baseOption, emphasised, tooltipText, type ChartPalette } from "./palette";
import { seriesStyle } from "./style";
import { axisNumber, niceBounds } from "./ticks";

export type { ChartPalette } from "./palette";

/** A single number is text, so it has no drawing. */
export type DrawnModel = Exclude<ChartModel, NumberModel>;

const HEIGHT = { plot: 300, barMin: 140, barFrame: 56, bar: 34, field: 30 } as const;

export function chartHeight(model: DrawnModel): number {
  switch (model.type) {
    case "bar":
    case "stacked":
    case "share": {
      if (model.overTime && model.type !== "bar") return HEIGHT.plot;
      // Bars of several series stand below each other, parts of a whole in one bar.
      const beside = model.type === "bar" ? Math.max(1, model.series.length * 0.7) : 1;
      return Math.max(
        HEIGHT.barMin,
        HEIGHT.barFrame + model.categories.length * HEIGHT.bar * beside,
      );
    }
    case "heatmap":
      return HEIGHT.barFrame + model.rows.length * HEIGHT.field;
    case "line":
    case "area":
    case "scatter":
    case "histogram":
      return HEIGHT.plot;
  }
}

function histogramOption(model: HistogramModel, palette: ChartPalette, animate: boolean) {
  return {
    ...baseOption(palette, animate),
    tooltip: {
      ...baseOption(palette, animate).tooltip,
      formatter: ({ dataIndex }: { dataIndex: number }) => {
        const [label = "", count = ""] = model.table.rows[dataIndex] ?? [];
        return tooltipText([label, `${count} ${count === "1" ? "row" : "rows"}`]);
      },
    },
    grid: { left: 8, right: 16, top: 28, bottom: 8, containLabel: true },
    xAxis: {
      type: "category",
      data: model.bins.map((bin) => bin.label),
      axisLabel: { color: palette.muted, hideOverlap: true },
      axisLine: { lineStyle: { color: palette.ink } },
      axisTick: { show: false },
    },
    yAxis: {
      type: "value",
      minInterval: 1,
      axisLabel: { color: palette.muted, formatter: axisNumber },
      splitLine: { lineStyle: { color: palette.rule } },
    },
    series: [
      {
        type: "bar",
        // The bars touch but for a thin line, because the values run on from one to the next.
        barCategoryGap: 2,
        itemStyle: { color: palette.accent, borderRadius: [2, 2, 0, 0] },
        label: {
          show: true,
          position: "top",
          ...emphasised(palette),
          formatter: ({ dataIndex }: { dataIndex: number }) =>
            model.bins[dataIndex]?.count ? (model.table.rows[dataIndex]?.[1] ?? "") : "",
        },
        data: model.bins.map((bin) => bin.count),
      },
    ],
  };
}

function scatterOption(model: ScatterModel, palette: ChartPalette, animate: boolean) {
  const base = baseOption(palette, animate);
  const axis = (name: string) => ({
    type: "value",
    // Where the dots lie to each other is the point, so an axis need not start at zero.
    scale: true,
    name,
    nameLocation: "middle",
    nameTextStyle: { color: palette.muted, fontFamily: palette.fontFamily },
    axisLabel: { color: palette.muted, formatter: axisNumber, hideOverlap: true },
    axisLine: { show: true, lineStyle: { color: palette.rule } },
    splitLine: { lineStyle: { color: palette.rule } },
  });
  const across = axis(model.xName);
  return {
    ...base,
    tooltip: {
      ...base.tooltip,
      formatter: (at: { seriesIndex: number; dataIndex: number }) => {
        const group = model.groups[at.seriesIndex];
        const point = group?.points[at.dataIndex];
        if (!group || !point) return "";
        return tooltipText([
          ...(model.groups.length > 1 ? [group.name] : []),
          `${model.xName} ${point.xLabel}`,
          `${model.yName} ${point.yLabel}`,
        ]);
      },
    },
    grid: { left: 24, right: 24, top: 12, bottom: 28, containLabel: true },
    xAxis: {
      ...across,
      nameGap: 28,
      ...(model.overTime
        ? { type: "time", axisLabel: { color: palette.muted, hideOverlap: true } }
        : {}),
    },
    yAxis: { ...axis(model.yName), nameGap: 44 },
    series: model.groups.map((group, index) => {
      const { colour, marker } = seriesStyle(index);
      return {
        type: "scatter",
        name: group.name,
        symbol: marker,
        symbolSize: 9,
        itemStyle: {
          color: palette[colour],
          opacity: 0.8,
          borderColor: palette.surface,
          borderWidth: 1,
        },
        data: group.points.map((point) => [point.x, point.y]),
      };
    }),
  };
}

/** The share of the full colour that the weakest field gets, so it is still a field. */
const WEAKEST = 8;
const PERCENT = 100;
/** Up to here a value is printed in its field. Past it the tooltip and the table have it. */
const PRINTED = { columns: 12, chars: 7 } as const;

/** The colour of a value: one colour from weak to strong, or two that meet at zero. */
export function heatColour(
  model: Pick<HeatmapModel, "low" | "high">,
  value: number,
  palette: Pick<ChartPalette, "surface" | "accent" | "review">,
): string {
  const { low, high } = model;
  const reach = Math.max(Math.abs(low), Math.abs(high));
  const part = low < 0 ? Math.abs(value) / reach : high === low ? 1 : (value - low) / (high - low);
  const top = (value < 0 ? palette.review : palette.accent) as Hex;
  if (!HEX.test(top) || !HEX.test(palette.surface)) return top;
  return mix(top, palette.surface as Hex, WEAKEST + part * (PERCENT - WEAKEST));
}

/** The contrast text needs, and the two that reach it where neither ink nor ground does. */
const { textContrast } = defaults.themes;
const EXTREMES = ["#000000", "#ffffff"] as const;

/** The colour of a value printed on a field, so that it can be read on every shade. */
export function textOn(fill: string, palette: Pick<ChartPalette, "ink" | "surface">): string {
  const own = [palette.ink, palette.surface];
  if (![fill, ...own].every((colour) => HEX.test(colour))) return palette.ink;
  const strongest = (colours: readonly string[]) =>
    colours
      .map((colour) => ({ colour, ratio: contrast(colour as Hex, fill as Hex) }))
      .reduce((a, b) => (b.ratio > a.ratio ? b : a));
  const best = strongest(own);
  return best.ratio >= textContrast ? best.colour : strongest(EXTREMES).colour;
}

function heatmapOption(model: HeatmapModel, palette: ChartPalette, animate: boolean) {
  const base = baseOption(palette, animate);
  const print =
    model.columns.length <= PRINTED.columns &&
    model.cells.every((cell) => cell.label.length <= PRINTED.chars);
  const side = (data: string[], color: string) => ({
    type: "category",
    data,
    axisLine: { show: false },
    axisTick: { show: false },
    splitArea: { show: false },
    axisLabel: { color, width: 140, overflow: "truncate", hideOverlap: true },
  });
  return {
    ...base,
    tooltip: {
      ...base.tooltip,
      formatter: ({ dataIndex }: { dataIndex: number }) => {
        const cell = model.cells[dataIndex];
        if (!cell) return "";
        return tooltipText([`${model.columns[cell.column]}, ${model.rows[cell.row]}`, cell.label]);
      },
    },
    grid: { left: 8, right: 16, top: 8, bottom: 8, containLabel: true },
    xAxis: side(model.columns, palette.muted),
    yAxis: { ...side(model.rows, palette.ink), inverse: true },
    series: [
      {
        // A drawn bar for each field. The colours are worked out here, with the text on them.
        type: "custom",
        renderItem: (
          _: unknown,
          api: {
            value: (at: number) => number;
            coord: (at: [number, number]) => [number, number];
            size: (at: [number, number]) => [number, number];
          },
        ) => {
          const cell = model.cells[api.value(2)];
          if (!cell) return null;
          const [x, y] = api.coord([cell.column, cell.row]);
          const [width, height] = api.size([1, 1]);
          const fill = heatColour(model, cell.value, palette);
          return {
            type: "rect",
            shape: {
              x: x - width / 2 + 1,
              y: y - height / 2 + 1,
              width: width - 2,
              height: height - 2,
              r: 2,
            },
            style: { fill },
            ...(print
              ? {
                  textContent: {
                    style: {
                      text: cell.label,
                      ...emphasised(palette),
                      fill: textOn(fill, palette),
                      fontSize: 12,
                    },
                  },
                  textConfig: { position: "inside" },
                }
              : {}),
          };
        },
        data: model.cells.map((cell, at) => [cell.column, cell.row, at]),
      },
    ],
  };
}

/** ECharts option for a validated model. Colours come from tokens passed in, never constants. */
export function buildOption(
  model: DrawnModel,
  palette: ChartPalette,
  animate: boolean,
): EChartsCoreOption {
  switch (model.type) {
    case "histogram":
      return histogramOption(model, palette, animate);
    case "scatter":
      return scatterOption(model, palette, animate);
    case "heatmap":
      return heatmapOption(model, palette, animate);
    case "line":
    case "area":
    case "bar":
    case "stacked":
    case "share":
      return seriesOption(model, palette, animate);
  }
}
