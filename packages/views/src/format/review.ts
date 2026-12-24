import {
  unknownKind,
  type ChangeAction,
  type ChangePlan,
  type Environment,
  type NamedCell,
  type RecoveryCoverage,
  type RowChange,
} from "@mirno/contracts";
import { inert } from "./inert";

interface ActionWords {
  verb: string;
  /** What stands between the rows and their table. */
  into: string;
  /** What one approval of one row, and of many, is for. */
  one: string;
  many: string;
  /** What its rows are called, one and many. */
  row: readonly [string, string];
  /** What a receipt says was done. */
  done: string;
}

const UPDATE: ActionWords = {
  verb: "Update",
  into: "in",
  one: "update",
  many: "updates",
  row: ["row", "rows"],
  done: "Changed",
};
const ACTIONS: Record<ChangeAction, ActionWords> = {
  update: UPDATE,
  insert: {
    verb: "Add",
    into: "to",
    one: "new row",
    many: "new rows",
    row: ["new row", "new rows"],
    done: "Added",
  },
  delete: {
    verb: "Delete",
    into: "from",
    one: "deletion",
    many: "deletions",
    row: ["row to delete", "rows to delete"],
    done: "Deleted",
  },
};

/** The words for what a change does. One that this window does not know is a change of rows. */
export const actionWords = (action: ChangeAction): ActionWords =>
  (ACTIONS as Partial<typeof ACTIONS>)[action] ?? unknownKind(action as never, UPDATE, "change");

export function pluralRows(count: number): string {
  return `${count} ${count === 1 ? "row" : "rows"}`;
}

export function reviewHeading(plan: ChangePlan, place: string): string {
  const { verb, into } = actionWords(plan.action);
  return `${verb} ${pluralRows(plan.rows.length)} ${into} ${plan.table.name} on ${place}?`;
}

/** Which rows a change is about, above the list of them. */
export function changedRows({ action, rows, table }: ChangePlan): string {
  const { row } = actionWords(action);
  return `${rows.length} ${row[rows.length === 1 ? 0 : 1]} in ${inert(table.name)}`;
}

/** The words of the button that asks for an approval. */
export function approveLabel({ action, rows }: Pick<ChangePlan, "action" | "rows">): string {
  const { one, many } = actionWords(action);
  return `Approve ${rows.length} ${rows.length === 1 ? one : many} once`;
}

/** What the values in the review are called. A new row has none before, a deleted one none after. */
export function reviewWords(action: ChangeAction): ValueWords {
  if (action === "insert") return { after: "New" };
  if (action === "delete") return { before: "Current" };
  return { before: "Current", after: "Proposed" };
}

/** What the database adds to new rows by itself. Null when it adds nothing. */
export function filledInSentence({ filledIn }: Pick<ChangePlan, "filledIn">): string | null {
  if (filledIn.length === 0) return null;
  return `The database fills in ${LIST.format(filledIn.map(inert))}.`;
}

const LIST = new Intl.ListFormat("en", { type: "conjunction" });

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

/** What the two values of a changed column are called. A side without a word is not shown. */
export interface ValueWords {
  before?: string;
  after?: string;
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
  // A row that is added has no values before.
  for (const { column } of first.before.length > 0 ? first.before : first.after) {
    for (const role of ["before", "after"] as const) {
      if (words[role] === undefined) continue;
      columns.push({ id: `${role}:${column}`, header: `${words[role]} ${column}`, role, column });
    }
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
