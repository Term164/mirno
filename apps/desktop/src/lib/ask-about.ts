import type { Connection, ErrorCode, ServiceError } from "@mirno/contracts";
import { changesOff } from "./rules/proposal-state";
import type { AppState } from "./state/app.svelte";
import type { UiPart } from "./state/conversation.svelte";
import type { TabQuestion } from "./state/ask.svelte";
import type { QueryRunner } from "./state/query-runner.svelte";
import type { QueryTab } from "./state/tabs.svelte";
import type { Idea } from "./suggest";

/** Problems that another statement can solve. The others are about the connection or the window. */
const FIXABLE: ReadonlySet<ErrorCode> = new Set<ErrorCode>([
  "SQL_NOT_UNDERSTOOD",
  "SQL_FUNCTION_NOT_APPROVED",
  "DATABASE_ERROR",
  "TIMED_OUT",
]);

/** What went wrong with the last run, when an agent can look for the cause in its SQL. */
export function fixableProblem(tab: QueryTab): ServiceError | null {
  const result = tab.activeResult;
  const problem = tab.runError ?? (result?.status === "failed" ? result.error : null);
  return problem && FIXABLE.has(problem.code) ? problem : null;
}

/** Whether an agent can be asked to draft a change of the rows in front. */
export function canDescribeChange(
  tab: QueryTab,
  connection: Connection | null,
  agent: boolean,
): boolean {
  return (
    agent &&
    connection !== null &&
    tab.view === "table" &&
    tab.activeResult?.status === "ready" &&
    // Of counts or joined tables nobody can tell which row to change.
    tab.activeResult.cells.rules?.kind === "editable" &&
    changesOff(connection) === null
  );
}

export const FIX_IT: Idea = {
  label: "Fix it for me",
  question: "This statement did not run. Find out why, correct it and run it.",
};

export const EXPLAIN_IT: Idea = {
  label: "Explain it to me",
  question:
    "Explain in plain words how the database runs this statement, and which step takes the most.",
};

export const MAKE_IT_FASTER: Idea = {
  label: "Make it faster",
  question: "Look at how the database runs this statement. What would make it faster?",
};

export const TABLE_IDEAS: readonly Idea[] = [
  { label: "What is it for?", question: "What is this table for, and what does a row stand for?" },
  { label: "How is it used?", question: "How do other tables use this table?" },
];

export const CHECK_IT: Idea = {
  label: "What should I check?",
  question: "What should I check before I decide on this change?",
};

/** What of an answer the tab in front shows. Beside it, the conversation does not show it again. */
export function madeInFront(app: AppState): UiPart[] {
  const ask = app.tabs.active?.askInFront();
  return ask?.made(app.threads.conversations.answerTo(ask.asked)?.parts ?? []) ?? [];
}

/**
 * A question about the rows in front. The tab they are in goes along, and the table when they are
 * rows of one: SQL that reads a restricted column is held back, so the tab alone may not say it.
 */
export function aboutResult(tab: QueryTab, text: string): TabQuestion {
  const rules = tab.activeResult?.cells.rules;
  return {
    connectionId: tab.connectionId,
    text,
    attachments: [tab.artifactId],
    ...(rules?.kind === "editable" && { about: { kind: "table", table: rules.table } }),
  };
}

/** A question about the statement at the caret, and why it did not run. */
export async function aboutStatement(
  runner: QueryRunner,
  tab: QueryTab,
  text: string,
): Promise<TabQuestion> {
  const problem = fixableProblem(tab);
  const { active } = tab;
  // A run that failed later on is about the text that ran, which may have been edited since.
  const failed = problem && !tab.runError && active ? active : null;
  const statement = failed ?? (await runner.statementAtCaret(tab));
  tab.askedSql = statement?.sql ?? null;
  return {
    connectionId: tab.connectionId,
    text,
    ...(statement && {
      about: {
        kind: "statement",
        sql: statement.sql,
        params: statement.params,
        problem: problem?.message ?? null,
      },
    }),
  };
}
