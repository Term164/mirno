import type { ConnectionStatus, NextAction } from "@mirno/contracts";
import { formatCount, formatUtc, type NoticeTone } from "@mirno/views/plain";
import { staleTitle } from "./stale";

/** What pressing a notice button does. The pane maps each to a call, so the rule stays pure. */
export type NoticeEffect =
  | { kind: "reconnect" }
  | { kind: "run" }
  | { kind: "runVersion"; version: number }
  /** The open version again, or the tab when none is open. */
  | { kind: "runAgain" }
  | { kind: "editSql" }
  | { kind: "fillBindings" }
  | { kind: "copyToCurrentRevision" }
  | { kind: "openProviderSetup" };

export interface NoticeButton {
  label: string;
  effect: NoticeEffect;
  /** Why the button cannot be pressed. Null when it can. */
  disabled: string | null;
}

export interface NoticeSpec {
  tone: NoticeTone;
  title: string;
  body?: string;
  live: "status" | "alert" | "none";
  compact: boolean;
  buttons: NoticeButton[];
  /** The follow-up the service suggested. The pane turns it into the buttons it can really offer. */
  followUp?: NextAction | undefined;
}

/** Which box of the pane the notice sits in. */
export type NoticeSlot = "notice" | "empty";

export interface PlacedNotice {
  slot: NoticeSlot;
  spec: NoticeSpec;
}

export interface ResultStateInput {
  view: "table" | "chart" | "explain";
  runError: { message: string; nextAction?: NextAction | undefined } | null;
  connection: { name: string; status: ConnectionStatus["kind"] } | null;
  isCopy: boolean;
  /** The version in use, or null when nothing has run. */
  version: number | null;
  result: {
    status: "loading" | "running" | "ready" | "cancelled" | "failed" | "expired";
    loadedCount: number;
    rowCount: number;
    executedAt: string | null;
    cancelConfirmed: boolean;
    error: { message: string; nextAction?: NextAction | undefined } | null;
  } | null;
  /** "Run on Orders" or "Run". */
  runName: string;
  runShortcut: string | null;
  cancelShortcut: string | null;
}

const spec = (
  tone: NoticeTone,
  title: string,
  options: Partial<Omit<NoticeSpec, "tone" | "title">> = {},
): NoticeSpec => ({ tone, title, live: "none", compact: false, buttons: [], ...options });

/** Everything the pane says about the state of the result, in the order it is shown. */
export function resultNotices(input: ResultStateInput): PlacedNotice[] {
  const { connection, result, version, runError } = input;
  const connected = connection?.status === "connected";
  const targetName = connection?.name ?? "Unknown connection";
  const notices: PlacedNotice[] = [];
  const add = (slot: NoticeSlot, notice: NoticeSpec) => notices.push({ slot, spec: notice });

  const runAgain = (versionNumber: number, why: string): NoticeButton => ({
    label: "Run again",
    effect: { kind: "runVersion", version: versionNumber },
    disabled: connected ? null : why,
  });

  if (runError) {
    add(
      "notice",
      spec("production", "This did not run", {
        body: runError.message,
        live: "alert",
        followUp: runError.nextAction,
      }),
    );
  }

  if (result !== null && result.status === "ready" && !connected) {
    add(
      "notice",
      spec("review", staleTitle(targetName, connection?.status ?? null), {
        compact: true,
        live: "status",
        body: `These rows are from ${result.executedAt ? formatUtc(result.executedAt) : "an earlier run"}. They may be out of date.`,
        buttons: [
          ...(connection
            ? [{ label: "Reconnect", effect: { kind: "reconnect" } as const, disabled: null }]
            : []),
          { label: "Run again", effect: { kind: "run" }, disabled: "Reconnect first." },
        ],
      }),
    );
  }

  if (version === null) {
    if (!runError) {
      add(
        "empty",
        spec("neutral", input.isCopy ? "Nothing has run on this copy" : "Nothing has run yet", {
          body: `Results appear here after you press ${input.runName}.${input.runShortcut ? ` ${input.runShortcut} runs the statement under the cursor.` : ""}`,
        }),
      );
    }
    return notices;
  }
  if (result === null) {
    add(
      "empty",
      spec("neutral", `Version ${version} has no result`, {
        body: "It did not finish, so there are no rows to show. The SQL is kept.",
        live: "status",
        buttons: [runAgain(version, "Reconnect first.")],
      }),
    );
  } else if (result.status === "expired") {
    add(
      "empty",
      spec("review", "This result has expired", {
        body: "The rows are no longer kept in memory. The query and its settings are unchanged.",
        live: "status",
        buttons: [runAgain(version, `${targetName} is not connected.`)],
      }),
    );
  } else if (result.status === "failed") {
    add(
      "empty",
      spec("production", "The query failed", {
        body: result.error?.message ?? "The database reported an error.",
        live: "alert",
        followUp: result.error?.nextAction,
      }),
    );
  } else if (result.status === "ready" && result.rowCount === 0) {
    add(
      "empty",
      spec("neutral", "No rows matched", {
        body: "The query ran and returned no rows. That is a result, not an error.",
      }),
    );
  } else if (result.status !== "loading" && input.view === "table") {
    if (result.status === "cancelled") {
      add(
        "notice",
        spec(
          result.cancelConfirmed ? "neutral" : "review",
          result.cancelConfirmed ? "Cancelled" : "Stop requested",
          {
            compact: true,
            live: "status",
            body: result.cancelConfirmed
              ? `${formatCount(result.loadedCount)} rows arrived before it stopped.`
              : "The server has not confirmed that the query stopped.",
            buttons: [{ label: "Run again", effect: { kind: "run" }, disabled: null }],
          },
        ),
      );
    } else if (result.status === "running") {
      add(
        "notice",
        spec("info", `Running on ${targetName}`, {
          compact: true,
          body: `${formatCount(result.loadedCount)} rows so far.${input.cancelShortcut ? ` ${input.cancelShortcut} stops it.` : ""}`,
        }),
      );
    }
  }
  return notices;
}
