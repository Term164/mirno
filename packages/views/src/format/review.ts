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

export function reviewHeading(plan: ChangePlan, environmentLabel: string): string {
  const verb = changeVerb(plan.sql);
  return `${verb} ${pluralRows(plan.rows.length)} in ${plan.table.name} on ${environmentLabel}?`;
}

export function approveLabel(plan: ChangePlan): string {
  const verb = changeVerb(plan.sql).toLowerCase();
  const count = plan.rows.length;
  return `Approve ${count} ${count === 1 ? verb : `${verb}s`} once`;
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
  /** Key columns are identifiers: left-aligned, monospace. Changed columns show the new value in bold. */
  role: "key" | "before" | "after";
  column: string;
}

export function reviewColumns(plan: ChangePlan): ReviewColumn[] {
  const columns: ReviewColumn[] = plan.keyColumns.map((column) => ({
    id: `key:${column}`,
    header: column,
    role: "key",
    column,
  }));
  for (const column of plan.changedColumns) {
    columns.push({ id: `before:${column}`, header: `Current ${column}`, role: "before", column });
    columns.push({ id: `after:${column}`, header: `Proposed ${column}`, role: "after", column });
  }
  return columns;
}

export function reviewCell(row: RowChange, column: ReviewColumn): NamedCell["value"] | undefined {
  const source =
    column.role === "key" ? row.key : column.role === "before" ? row.before : row.after;
  return findNamed(source, column.column);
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
