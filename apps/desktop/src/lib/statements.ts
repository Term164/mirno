import type { Classification, StatementSpan } from "@mirno/contracts";
import { byteOffsetToIndex } from "./utf8";

/** Why there is nothing to propose. */
export const NO_CHANGE_AT_CARET = "There is no change of rows at the cursor to review.";
/** What of everything that changes data can go through a review. The service says where. */
export const REVIEWED_ACTIONS: ReadonlySet<string> = new Set(["update", "insert", "delete"]);
export const ONLY_ROWS =
  "Mirno changes rows with an UPDATE, an INSERT or a DELETE, and nothing else.";

export interface LocatedStatement {
  /** UTF-16 range in the editor text. */
  from: number;
  to: number;
  sql: string;
  classification: Classification;
}

/** Converts service spans, which are UTF-8 byte offsets, into editor ranges. */
export function locateStatements(
  text: string,
  spans: readonly StatementSpan[],
): LocatedStatement[] {
  return spans
    .map((span) => {
      const from = byteOffsetToIndex(text, span.start);
      const to = byteOffsetToIndex(text, span.end);
      return { from, to, sql: text.slice(from, to).trim(), classification: span.classification };
    })
    .filter((statement) => statement.sql !== "");
}

/**
 * The statement the caret is in. A caret in whitespace between statements belongs to the one
 * before it, which is where people usually are after typing a semicolon.
 */
export function statementAt(
  statements: readonly LocatedStatement[],
  caret: number,
): LocatedStatement | null {
  if (statements.length === 0) return null;
  let previous: LocatedStatement | null = null;
  for (const statement of statements) {
    if (caret >= statement.from && caret <= statement.to) return statement;
    if (statement.to < caret) previous = statement;
    if (statement.from > caret) return previous ?? statement;
  }
  return previous;
}

/** Where the caret and the selection are, as UTF-16 positions. */
export interface Caret {
  cursor: number;
  from: number;
  to: number;
}

/** What a run sends, with the number of values it needs. */
export interface ChosenStatement {
  sql: string;
  parameters: number;
  /**
   * The text is a part of a statement that has more placeholders than the part. Plain `?` marks
   * then do not say which values belong to them.
   */
  unclearValues: boolean;
}

const parametersOf = (statement: LocatedStatement | null): number =>
  statement?.classification.kind === "read" ? statement.classification.parameters : 0;

const total = (statements: readonly LocatedStatement[]): number =>
  statements.reduce((sum, statement) => sum + parametersOf(statement), 0);

/** How many values the statement at the caret takes. */
export const parametersAt = (statements: readonly LocatedStatement[], caret: Caret): number =>
  parametersOf(statementAt(statements, caret.cursor));

/** The statement at the caret when it is a change that can be reviewed. */
export function writeAt(statements: readonly LocatedStatement[], caret: Caret): string | null {
  const statement = statementAt(statements, caret.cursor);
  const { classification } = statement ?? {};
  return classification?.kind === "write" && REVIEWED_ACTIONS.has(classification.action)
    ? (statement?.sql ?? null)
    : null;
}

/** Picks what to run: the selection, or the statement the caret is in. */
export async function chooseStatement(
  text: string,
  caret: Caret,
  statementsOf: (sql: string) => Promise<readonly LocatedStatement[]>,
): Promise<ChosenStatement | null> {
  if (text.trim() === "") return null;
  const statements = await statementsOf(text);
  if (caret.from !== caret.to) {
    const sql = text.slice(caret.from, caret.to);
    if (sql.trim() === "") return null;
    // The selection is counted as the text it is, because that text alone is sent.
    const parameters = total(await statementsOf(sql));
    const around = statements.find((s) => s.from <= caret.from && s.to >= caret.to) ?? null;
    return { sql, parameters, unclearValues: parameters > 0 && parametersOf(around) > parameters };
  }
  const located = statementAt(statements, caret.cursor);
  return {
    sql: located?.sql ?? text,
    parameters: parametersOf(located),
    unclearValues: false,
  };
}
