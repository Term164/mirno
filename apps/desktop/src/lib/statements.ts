import type { Classification, StatementSpan } from "@mirno/contracts";
import { byteOffsetToIndex } from "./utf8";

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
}

const parametersOf = (statement: LocatedStatement): number =>
  statement.classification.kind === "read" ? statement.classification.parameters : 0;

/**
 * Picks what to run: the whole text, the selection, or the statement the caret is in. `held` is how
 * many values the tab has, used where the text alone does not say how many are needed.
 */
export function chooseStatement(
  text: string,
  statements: readonly LocatedStatement[],
  caret: Caret,
  scope: "statement" | "script",
  held: number,
): ChosenStatement | null {
  if (text.trim() === "") return null;
  if (scope === "script") {
    return { sql: text, parameters: statements.reduce((sum, s) => sum + parametersOf(s), 0) };
  }
  if (caret.from !== caret.to) {
    const sql = text.slice(caret.from, caret.to);
    if (sql.trim() === "") return null;
    const within = statements.find((s) => s.from <= caret.from && s.to >= caret.to);
    const known = within?.classification.kind === "read";
    return { sql, parameters: within && known ? parametersOf(within) : held };
  }
  const located = statementAt(statements, caret.cursor);
  return located
    ? { sql: located.sql, parameters: parametersOf(located) }
    : { sql: text, parameters: held };
}
