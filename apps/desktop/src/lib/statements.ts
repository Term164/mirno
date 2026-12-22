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
