/** Display helpers. Cells, counts and times come from the same formatters as the window. */

import type { Cell, ResultColumn } from "@mirno/contracts";
import { alignmentFor, displayCell, shortUtcDate } from "@mirno/views/plain";

export interface CellView {
  /** Text to show, already escaped. Empty for NULL and for empty text, which are drawn as markers. */
  text: string;
  kind: "null" | "empty" | "value";
  /** Quantities align right. Identifiers and text align left. */
  numeric: boolean;
  truncated: boolean;
  /** Spoken form for markers and cut values. */
  label: string | null;
}

export function describeCell(cell: Cell, column: ResultColumn): CellView {
  const shown = displayCell(cell);
  switch (shown.kind) {
    case "null":
      return { text: "", kind: "null", numeric: false, truncated: false, label: "NULL" };
    case "empty":
      return { text: "", kind: "empty", numeric: false, truncated: false, label: "empty text" };
    default:
      return {
        text: shown.text,
        kind: "value",
        numeric: shown.kind === "number" && alignmentFor(column) === "end",
        truncated: shown.truncated,
        label: shown.truncated ? shown.description : null,
      };
  }
}

/** Plain text for a value the statement ran with. */
export function cellText(cell: Cell): string {
  return displayCell(cell).text;
}

const COMPACT = new Intl.NumberFormat("en-US", {
  notation: "compact",
  maximumSignificantDigits: 3,
});

/** "1.5M", "\u22123". Short enough for an axis. */
export function compactNumber(value: number): string {
  return COMPACT.format(value).replace("-", "\u2212");
}

/** "26 Oct" for a date or timestamp text, in UTC. Other text is returned as it is. */
export function axisDate(text: string): string {
  return /^\d{4}-\d{2}-\d{2}/.test(text) ? (shortUtcDate(text) ?? text) : text;
}
