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
