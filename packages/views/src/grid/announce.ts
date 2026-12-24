import { unknownKind, type SavedFile, type TruncationReason } from "@mirno/contracts";
import { formatCount } from "../format/cell";
import { inert } from "../format/inert";
import type { CopyResult, SortState } from "./model";

const plural = (count: number, one: string, many: string): string =>
  `${count} ${count === 1 ? one : many}`;

export function sortAnnouncement(sort: SortState | null, columnName: string): string {
  if (!sort) return "Sort cleared.";
  return `Sorted loaded rows by ${columnName}, ${sort.direction === "asc" ? "ascending" : "descending"}. This does not change the query.`;
}

export function sortLabel(sort: SortState | null, columnName: string): string {
  if (!sort) return "";
  return `Sorted by ${columnName}, ${sort.direction === "asc" ? "ascending" : "descending"}`;
}

export function filterAnnouncement(text: string, matched: number, loaded: number): string {
  if (text.trim() === "") return "Filter cleared.";
  return `Filter matched ${formatCount(matched)} of ${formatCount(loaded)} loaded rows.`;
}

export const CHECKING_EDITING = "Mirno is still checking whether these rows can be edited.";
export const EDITS_BEFORE_DELETING =
  "Some cells here are edited. Review or discard those edits before you delete rows.";
export const NOT_LOADED = "This row has not been loaded yet.";
export const NOT_SHOWN_IN_FULL = "The value is not shown in full, so it cannot be edited here.";
export const NOT_SUPPORTED = "Mirno cannot show this value, so it cannot be edited here.";
export const MIXED_LINE_BREAKS =
  "The value mixes different kinds of line breaks, and an edit here would change them all.";
export const BINARY = "Binary values cannot be edited here.";

export function editAnnouncement(columnName: string, row: number, edited: boolean): string {
  const place = `${columnName} in row ${formatCount(row)}`;
  return edited ? `${place} is edited. Nothing is saved.` : `${place} is as in the database.`;
}

/** "Delete row" and "Delete 3 rows", for the menu of a cell. */
export const deleteLabel = (rows: number): string =>
  rows === 1 ? "Delete row" : `Delete ${formatCount(rows)} rows`;

/** "3 edited cells in 2 rows" */
export function editedText(cells: number, rows: number): string {
  return `${plural(cells, "edited cell", "edited cells")} in ${plural(rows, "row", "rows")}`;
}

export const CANNOT_SORT =
  "The values of this column are hidden, so the table cannot be sorted by it.";
export const SELECT_CELLS_FIRST = "Select cells first.";
export const COPY_REFUSED = "The browser did not allow copying.";

export function selectedAllAnnouncement(rowCount: number): string {
  return `Selected all ${formatCount(rowCount)} rows.`;
}

export function copyAnnouncement(
  result: Pick<CopyResult, "rows" | "cols" | "incomplete" | "formulaRisk">,
  options: { headers: boolean; spreadsheet: boolean },
): string {
  const parts = [
    `Copied ${plural(result.rows, "row", "rows")}, ${plural(result.cols, "column", "columns")}`,
    options.headers ? " with headers" : "",
    options.spreadsheet ? " for a spreadsheet" : "",
    ".",
    result.incomplete
      ? " Some values were previews or placeholders, not the full stored value."
      : "",
    result.formulaRisk && !options.spreadsheet
      ? " Some text starts with = + - or @ and a spreadsheet may run it as a formula. Use Copy selection for spreadsheets in the menu of a cell."
      : "",
  ];
  return parts.join("");
}

export function resizeAnnouncement(columnName: string, width: number): string {
  return `${columnName} is ${width} pixels wide.`;
}

/** Where the loaded rows stand against the whole result, in the toolbar. */
export function scopeText(
  source: { rowCount: number; loadedCount: number },
  truncated: boolean,
): string {
  const total = formatCount(source.rowCount);
  const loaded = formatCount(source.loadedCount);
  if (truncated) {
    return `Covers the ${loaded} rows the query returned before it stopped. The full query has more rows. Change the query to reach them.`;
  }
  if (source.loadedCount < source.rowCount) {
    return `Covers ${loaded} of ${total} rows loaded so far. The full query is unchanged.`;
  }
  if (source.loadedCount === 1) {
    return "Covers the only row of this result. The query itself is unchanged.";
  }
  return `Covers all ${total} rows of this result. The query itself is unchanged.`;
}

/**
 * The same in a few words, for the toolbar. With a filter it counts what the filter kept, because
 * that is what the person is looking at. `null` when all rows are here, which needs no words.
 */
export function scopeLabel(
  source: { rowCount: number; loadedCount: number },
  truncated: boolean,
  matched: number | null,
): string | null {
  const loaded = formatCount(source.loadedCount);
  if (matched !== null) return `${formatCount(matched)} of ${loaded} loaded rows`;
  if (truncated) return source.loadedCount === 1 ? "First row" : `First ${loaded} rows`;
  if (source.loadedCount < source.rowCount)
    return `${loaded} of ${formatCount(source.rowCount)} rows loaded`;
  return null;
}

/** What a copy did, short enough to show next to the button. */
export function copyNotice(result: Pick<CopyResult, "rows" | "cols">): string {
  if (result.rows === 1 && result.cols === 1) return "Copied 1 value";
  return `Copied ${plural(result.rows, "row", "rows")}, ${plural(result.cols, "column", "columns")}`;
}

/** Some copied values are not the ones in the database, which nobody can see in the copy. */
export const COPY_INCOMPLETE =
  "Some copied values are not whole: long text is cut, and binary values are only described.";

/** What was saved as a file, short enough to show next to the button. */
export function savedNotice(file: Pick<SavedFile, "name" | "rows">): string {
  return `Saved ${plural(file.rows, "row", "rows")} as ${inert(file.name)}`;
}

/** What a saved file does not hold, or nothing when it holds everything. */
export function savedCaveat(
  file: Pick<SavedFile, "notWhole">,
  missing: "query" | "table" | null,
): string {
  const said: string[] = [];
  if (missing) said.push(`The file has the rows shown here. The ${missing} has more.`);
  if (file.notWhole > 0)
    said.push(
      `${plural(file.notWhole, "value is", "values are")} not whole in the file: very long text is cut, and binary values are only described.`,
    );
  return said.join(" ");
}

const ROW_LIMIT_TEXT = "Truncated. The query stopped at the row limit, so more rows exist.";

export function truncationText(reason: TruncationReason): string {
  switch (reason) {
    case "byteLimit":
      return "Truncated. The query stopped at the size limit, so more rows exist.";
    case "rowLimit":
      return ROW_LIMIT_TEXT;
    default:
      return unknownKind(reason, ROW_LIMIT_TEXT, "truncation reason");
  }
}
