/** Where everything of a line chart goes. The component only draws what this returns. */

import { defaults } from "@mirno/contracts";
import {
  inert,
  valueAxis,
  type SeriesMarker,
  type SeriesModel,
  type ValueAxis,
} from "@mirno/views/plain";

const G = defaults.lineChart;

export const HEIGHT = G.heightPx;
export const LEFT = G.leftPx;

export interface LinePoint {
  index: number;
  x: number;
  y: number;
}

export interface LineLayout {
  width: number;
  /** Wide enough to name lines at their ends. Otherwise a legend names them. */
  direct: boolean;
  plotW: number;
  axis: ValueAxis;
  ticks: { value: number; y: number }[];
  /** The categories that get a label, with their position. */
  xLabels: { index: number; x: number }[];
  lines: { name: string; path: string; points: LinePoint[] }[];
  showMarkers: boolean;
  /** End labels at the last point of each line, pushed apart so they never overlap. */
  endLabels: { index: number; name: string; y: number }[];
}

export function layoutLines(model: SeriesModel, width: number): LineLayout {
  const direct = width >= G.minDirectLabelWidthPx;
  const right = direct ? G.labelRoomPx : G.narrowRightPx;
  const plotW = Math.max(G.minPlotPx, width - LEFT - right);
  const plotH = HEIGHT - G.topPx - G.bottomPx;
  const count = model.categories.length;
  const values = model.series.map(({ points }) =>
    points.map((p) => (Number.isFinite(p.value) ? p.value : null)),
  );
  const axis = valueAxis(
    values.flat().filter((value): value is number => value !== null),
    G.ticks,
  );
  const x = (index: number) =>
    count === 1 ? LEFT + plotW / 2 : LEFT + (index * plotW) / (count - 1);
  const y = (value: number) =>
    G.topPx + plotH - ((value - axis.low) / (axis.high - axis.low)) * plotH;
  const step = Math.max(1, Math.ceil(count / Math.max(1, Math.floor(plotW / G.xLabelSpacingPx))));

  const lines = model.series.map(({ name }, line) => {
    let path = "";
    let open = false;
    const points: LinePoint[] = [];
    (values[line] ?? []).forEach((value, index) => {
      if (value === null) {
        open = false;
        return;
      }
      path += `${open ? "L" : "M"}${x(index).toFixed(1)} ${y(value).toFixed(1)}`;
      open = true;
      points.push({ index, x: x(index), y: y(value) });
    });
    return { name: inert(name), path, points };
  });

  const endLabels = lines
    .flatMap((line, index) => {
      const last = line.points.at(-1);
      return last ? [{ index, name: line.name, y: last.y }] : [];
    })
    .sort((a, b) => a.y - b.y);
  for (let i = 1; i < endLabels.length; i += 1) {
    const previous = endLabels[i - 1];
    const current = endLabels[i];
    if (previous && current && current.y - previous.y < G.endLabelGapPx) {
      current.y = previous.y + G.endLabelGapPx;
    }
  }

  return {
    width,
    direct,
    plotW,
    axis,
    ticks: axis.ticks.map((value) => ({ value, y: y(value) })),
    xLabels: model.categories.flatMap((_, index) =>
      index % step === 0 ? [{ index, x: x(index) }] : [],
    ),
    lines,
    showMarkers: count <= G.markersUpToPoints,
    endLabels,
  };
}

/** The path of one marker, centred on a point. */
export function markerPath(shape: SeriesMarker, cx: number, cy: number): string {
  const r = G.markerRadiusPx;
  switch (shape) {
    case "circle":
      return `M${cx - r} ${cy}a${r} ${r} 0 1 0 ${2 * r} 0a${r} ${r} 0 1 0 ${-2 * r} 0`;
    case "rect":
    case "roundRect":
      return `M${cx - r} ${cy - r}h${2 * r}v${2 * r}h${-2 * r}z`;
    case "triangle":
      return `M${cx} ${cy - r - 0.5}l${r + 0.5} ${2 * r + 1}h${-2 * (r + 0.5)}z`;
    case "diamond":
      return `M${cx} ${cy - r - 1}l${r + 1} ${r + 1}l${-r - 1} ${r + 1}l${-r - 1} ${-r - 1}z`;
    case "pin":
      return `M${cx - r} ${cy - r}h${2 * r}l${-r} ${2 * r}z`;
  }
}
