import {
  unknownKind,
  type ChangePlan,
  type Environment,
  type NamedCell,
  type RecoveryCoverage,
  type RowChange,
} from "@mirno/contracts";

export type ChangeVerb = "Update" | "Delete" | "Insert" | "Change";

/** First keyword of the statement. The engine owns the real classification; this only words the copy. */
export function changeVerb(sql: string): ChangeVerb {
  const first = /^\s*(?:--[^\n]*\n\s*|\/\*[\s\S]*?\*\/\s*)*([A-Za-z]+)/
    .exec(sql)?.[1]
    ?.toUpperCase();
  switch (first) {
    case "UPDATE":
      return "Update";
    case "DELETE":
      return "Delete";
    case "INSERT":
    case "REPLACE":
      return "Insert";
    default:
      return "Change";
  }
}

export function pluralRows(count: number): string {
  return `${count} ${count === 1 ? "row" : "rows"}`;
}

export function reviewHeading(plan: ChangePlan, place: string): string {
  const verb = changeVerb(plan.sql);
  return `${verb} ${pluralRows(plan.rows.length)} in ${plan.table.name} on ${place}?`;
}

/** The words of the button that asks for an approval. */
export function approveLabel(rows: number): string {
  return `Approve ${rows} ${rows === 1 ? "update" : "updates"} once`;
}

const WORDS = [
  "zero",
  "one",
  "two",
  "three",
  "four",
  "five",
  "six",
  "seven",
  "eight",
  "nine",
  "ten",
];

export function daysInWords(days: number): string {
  const word = WORDS[days] ?? String(days);
  return `${word} ${days === 1 ? "day" : "days"}`;
}

export function recoverySentence(recovery: RecoveryCoverage): string {
  if (recovery.kind === "revert") {
    return `Revert is available for ${daysInWords(recovery.retentionDays)} if these rows remain unchanged.`;
  }
  return `No revert is available. ${recovery.reason}`;
}

export function findNamed(
  cells: readonly NamedCell[],
  column: string,
): NamedCell["value"] | undefined {
  return cells.find((cell) => cell.column === column)?.value;
}

export interface ReviewColumn {
  id: string;
  header: string;
  /** Key columns are identifiers: left-aligned, monospace. The second value of a pair is bold where it differs. */
  role: "key" | "before" | "after";
  column: string;
}

/** What the two values of a changed column are called. */
export interface ValueWords {
  before: string;
  after: string;
  /** What it means when both values of a row are the same, where that needs a word. */
  same?: string;
}

/** The columns of a table of changed rows. All rows of one change have the same columns. */
export function reviewColumns(rows: readonly RowChange[], words: ValueWords): ReviewColumn[] {
  const first = rows[0];
  if (!first) return [];
  const columns: ReviewColumn[] = first.key.map(({ column }) => ({
    id: `key:${column}`,
    header: column,
    role: "key",
    column,
  }));
  for (const { column } of first.before) {
    columns.push({
      id: `before:${column}`,
      header: `${words.before} ${column}`,
      role: "before",
      column,
    });
    columns.push({
      id: `after:${column}`,
      header: `${words.after} ${column}`,
      role: "after",
      column,
    });
  }
  return columns;
}

export function reviewCell(row: RowChange, column: ReviewColumn): NamedCell["value"] | undefined {
  const source =
    column.role === "key" ? row.key : column.role === "before" ? row.before : row.after;
  return findNamed(source, column.column);
}

/** Two texts that look the same on the screen, because only spaces or line breaks differ. */
export function differsOnlyInSpaces(row: RowChange, column: string): boolean {
  const before = findNamed(row.before, column);
  const after = findNamed(row.after, column);
  if (before?.t !== "text" || after?.t !== "text" || before.v === after.v) return false;
  const words = (text: string) => text.trim().replace(/\s+/g, " ");
  return words(before.v) === words(after.v);
}

/** Both values of a column are the same. A value that is cut short may differ further on. */
export function staysAsItIs(row: RowChange, column: string): boolean {
  const after = findNamed(row.after, column);
  if (!after || ("truncated" in after && after.truncated)) return false;
  return JSON.stringify(findNamed(row.before, column)) === JSON.stringify(after);
}

/**
 * What differs in a row besides the values that the table shows, by name where that is known.
 * `unnamed` is said when every pair shows one value twice and nothing tells what differs.
 */
export function otherDifference(row: RowChange, unnamed: string): string | null {
  if (row.alsoChanged.length > 0) return `Also changed: ${row.alsoChanged.join(", ")}`;
  const same = row.after.length > 0 && row.after.every(({ column }) => staysAsItIs(row, column));
  return same ? unnamed : null;
}

/** Which colour a review carries. Targets that hold real data, or are not classified, look serious. */
export function reviewTone(environment: Environment): "production" | "accent" {
  switch (environment) {
    case "production":
    case "unclassified":
      return "production";
    case "local":
    case "sandbox":
    case "productionDump":
      return "accent";
    default:
      return unknownKind(environment, "production", "environment");
  }
}
