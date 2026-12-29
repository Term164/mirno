import { describe, expect, it } from "vitest";
import { resultNotices, type ResultStateInput } from "./result-state";

const base = (change: Partial<ResultStateInput> = {}): ResultStateInput => ({
  view: "table",
  runError: null,
  canPropose: false,
  changedSince: null,
  replacedSince: null,
  connection: { name: "Orders", status: "connected" },
  isCopy: false,
  version: 1,
  result: {
    status: "ready",
    loadedCount: 3,
    rowCount: 3,
    executedAt: "2026-12-22T09:00:00Z",
    cancelConfirmed: false,
    error: null,
  },
  runName: "Run on Orders",
  runShortcut: "Cmd+Enter",
  cancelShortcut: "Esc",
  ...change,
});
const result = (change: Partial<NonNullable<ResultStateInput["result"]>>) => ({
  ...base().result!,
  ...change,
});
const titles = (input: ResultStateInput) => resultNotices(input).map((n) => n.spec.title);

describe("resultNotices", () => {
  it("says nothing over a result that is ready and connected", () => {
    expect(resultNotices(base())).toEqual([]);
  });

  it("asks to run when nothing has run, and names a copy", () => {
    expect(titles(base({ version: null, result: null }))).toEqual(["Nothing has run yet"]);
    expect(titles(base({ version: null, result: null, isCopy: true }))).toEqual([
      "Nothing has run on this copy",
    ]);
  });

  it("leaves out the empty notice when a run error already says why", () => {
    const runError = { message: "No.", nextAction: undefined };
    expect(titles(base({ version: null, result: null, runError }))).toEqual(["This did not run"]);
  });

  it("marks rows stale and says reconnecting while the connection is connecting", () => {
    const connecting = base({ connection: { name: "Orders", status: "connecting" } });
    const [stale] = resultNotices(connecting);
    expect(stale?.spec.title).toBe("Stale. Orders is reconnecting.");
    expect(stale?.spec.buttons.map((b) => b.label)).toEqual(["Reconnect", "Run again"]);
    const gone = resultNotices(base({ connection: null }))[0];
    expect(gone?.spec.title).toBe("Stale. Unknown connection is not connected.");
    expect(gone?.spec.buttons.map((b) => b.label)).toEqual(["Run again"]);
  });

  it("offers Run again on an expired result only while connected", () => {
    const expired = result({ status: "expired" });
    const [up] = resultNotices(base({ result: expired }));
    expect(up?.spec.buttons[0]).toMatchObject({ label: "Run again", disabled: null });
    const down = resultNotices(
      base({ result: expired, connection: { name: "Orders", status: "disconnected" } }),
    ).at(-1);
    expect(down?.spec.buttons[0]?.disabled).toBe("Orders is not connected.");
  });

  it("explains a failed query and passes the suggested follow-up on", () => {
    const failed = resultNotices(
      base({
        result: result({ status: "failed", error: { message: "Boom.", nextAction: "retry" } }),
      }),
    )[0];
    expect(failed).toMatchObject({
      slot: "empty",
      spec: { title: "The query failed", body: "Boom.", followUp: "retry", live: "alert" },
    });
  });

  it("leaves an earlier failure out when a newer run did not start", () => {
    const runError = { message: "Only one statement can run at a time.", nextAction: undefined };
    const failed = result({ status: "failed", error: { message: "Boom." } });
    expect(titles(base({ result: failed, runError }))).toEqual(["This did not run"]);
  });

  it("offers to propose a refused statement that would change data", () => {
    const runError = { message: "This connection only reads.", nextAction: "editSql" as const };
    const refused = resultNotices(base({ runError, canPropose: true }))[0];
    expect(refused?.spec.buttons).toEqual([
      { label: "Review this change", effect: { kind: "proposeChange" }, disabled: null },
    ]);
    expect(resultNotices(base({ runError }))[0]?.spec.buttons).toEqual([]);
  });

  it("offers no review for a change that has none, and says what can be changed", () => {
    const runError = { code: "SQL_NOT_READ_ONLY" as const, message: "CREATE was refused." };
    const [refused] = resultNotices(base({ runError }));
    expect(refused?.spec.buttons).toEqual([]);
    expect(refused?.spec.body).toBe(
      "CREATE was refused. Mirno changes rows with an UPDATE, an INSERT or a DELETE, and nothing else.",
    );
    const [update] = resultNotices(base({ runError, canPropose: true }));
    expect(update?.spec.body).toBe("CREATE was refused.");
  });

  it("marks rows that were read before a change and offers to read again", () => {
    const changedSince = { title: "Fix a name", rows: 2, at: "2026-12-22T09:05:00Z" };
    const [notice] = resultNotices(base({ changedSince }));
    expect(notice).toMatchObject({
      slot: "notice",
      spec: {
        tone: "review",
        title: "Read before a change at 22 Dec 2026, 09:05 UTC",
        buttons: [{ label: "Run again", effect: { kind: "runAgain" }, disabled: null }],
      },
    });
    expect(notice?.spec.body).toContain('"Fix a name" changed 2 rows on Orders');
    const down = base({ changedSince, connection: { name: "Orders", status: "disconnected" } });
    expect(titles(down)).toEqual(["Stale. Orders is not connected."]);
  });

  it("says that rows came from the copy before, and not also from before a change", () => {
    const changedSince = { title: "Fix a name", rows: 2, at: "2026-12-22T09:05:00Z" };
    const input = base({ changedSince, replacedSince: "2026-12-22T09:06:00Z" });
    expect(titles(input)).toEqual(["Read from the copy before this one"]);
    expect(resultNotices(input)[0]?.spec.body).toContain("noticed at 22 Dec 2026, 09:06 UTC");
  });

  it("says no rows matched for an empty result", () => {
    expect(titles(base({ result: result({ rowCount: 0, loadedCount: 0 }) }))).toEqual([
      "No rows matched",
    ]);
  });

  it("tells running and cancelled apart in the table view only", () => {
    expect(titles(base({ result: result({ status: "running", loadedCount: 40 }) }))).toEqual([
      "Running on Orders",
    ]);
    expect(
      titles(base({ result: result({ status: "cancelled", cancelConfirmed: true }) })),
    ).toEqual(["Cancelled"]);
    expect(titles(base({ result: result({ status: "cancelled" }) }))).toEqual(["Stop requested"]);
    expect(titles(base({ view: "chart", result: result({ status: "cancelled" }) }))).toEqual([]);
  });

  it("stays quiet while the first rows load", () => {
    expect(titles(base({ result: result({ status: "loading", loadedCount: 0 }) }))).toEqual([]);
  });
});
