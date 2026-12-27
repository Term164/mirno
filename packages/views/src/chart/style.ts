/**
 * How a line is told apart from the others: colour, dash and marker. Past the fourth line the
 * colours repeat, and the dash, the marker and the label at the line end carry the difference.
 * The window and the view both read this, so a line looks the same in either.
 */

export type SeriesColour = "accent" | "info" | "review" | "ink";
export type SeriesMarker = "circle" | "diamond" | "triangle" | "rect" | "roundRect" | "pin";

export interface SeriesStyle {
  colour: SeriesColour;
  /** Dash and gap lengths in pixels. Empty for a solid line. */
  dash: readonly number[];
  marker: SeriesMarker;
}

const STYLES: readonly SeriesStyle[] = [
  { colour: "accent", dash: [], marker: "circle" },
  { colour: "info", dash: [8, 4], marker: "diamond" },
  { colour: "review", dash: [2, 3], marker: "triangle" },
  { colour: "ink", dash: [8, 4, 2, 4], marker: "rect" },
  { colour: "accent", dash: [1, 4], marker: "roundRect" },
  { colour: "info", dash: [12, 4], marker: "pin" },
];

export function seriesStyle(index: number): SeriesStyle {
  return STYLES[index % STYLES.length] as SeriesStyle;
}

/**
 * What a fill is marked with besides its colour. The marks are cut out in the colour of the ground,
 * so they show on a light theme and on a dark one. `swatch` is the same for the key beside the plot.
 */
export interface SeriesFill {
  decal: (ground: string) => Record<string, unknown> | undefined;
  /** A CSS background image. Empty for a plain fill. */
  swatch: string;
}

const stripes = (angle: 45 | -45): SeriesFill => ({
  decal: (color) => ({
    symbol: "rect",
    dashArrayX: [1, 0],
    dashArrayY: [2, 4],
    rotation: (angle * Math.PI) / 180,
    color,
  }),
  swatch: `repeating-linear-gradient(${angle}deg, var(--mirno-surface) 0 2px, transparent 2px 5px)`,
});

const FILLS: readonly SeriesFill[] = [
  { decal: () => undefined, swatch: "" },
  stripes(45),
  {
    decal: (color) => ({
      symbol: "circle",
      symbolSize: 0.9,
      dashArrayX: [3, 4],
      dashArrayY: [3, 4],
      color,
    }),
    swatch: "radial-gradient(var(--mirno-surface) 1.2px, transparent 1.6px) 0 0 / 5px 5px",
  },
  stripes(-45),
];

export function seriesFill(index: number): SeriesFill {
  return FILLS[index % FILLS.length] as SeriesFill;
}

/** The marker as a character, for the key. */
export const MARKER_TEXT: Readonly<Record<SeriesMarker, string>> = {
  circle: "\u25cf",
  diamond: "\u25c6",
  triangle: "\u25b2",
  rect: "\u25a0",
  roundRect: "\u25a0",
  pin: "\u25cf",
};
