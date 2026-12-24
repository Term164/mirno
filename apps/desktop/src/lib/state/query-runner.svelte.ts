import {
  toServiceError,
  type ChartSpec,
  type ExportFormat,
  type MirnoClient,
  type QueryId,
  type QueryParam,
  type SavedFile,
  type ServiceError,
} from "@mirno/contracts";
import { announcer } from "../announce.svelte";
import { bindingsFor } from "../params";
import { runBlock, type RunBlock } from "../rules/run";
import { chooseStatement, type LocatedStatement } from "../statements";
import type { StateHost } from "./host";
import { Latest } from "./latest";
import { isAbandoned } from "./run-lifecycle";
import { QueryRuns, ResultSet, loadStoredResult, type RunBinding } from "./results.svelte";
import type { ExplainState, QueryTab } from "./tabs.svelte";

type RunnerHost = Pick<
  StateHost,
  "client" | "workspace" | "connection" | "linkUp" | "findTab" | "homeOf"
>;

/** What Run and Explain send. */
interface RunRequest {
  sql: string;
  params: QueryParam[];
}

const EDITS_FIRST: ServiceError = {
  code: "INVALID_REQUEST",
  message: "Review or discard the edited cells first. Then Mirno can show other rows.",
};

/** Starts, stops and explains queries for tabs, and keeps their results. */
export class QueryRunner {
  readonly #host: RunnerHost;
  readonly runs: QueryRuns;
  readonly #loading = new WeakMap<ResultSet, Latest>();

  constructor(host: RunnerHost) {
    this.#host = host;
    this.runs = new QueryRuns(
      host.client,
      (run, queryId, binding, kind, skipped) => this.#onRun(run, queryId, binding, kind, skipped),
      (binding) => binding.artifactId !== null && host.homeOf(binding.artifactId) !== null,
    );
  }

  get #client(): MirnoClient {
    return this.#host.client;
  }

  #block(tab: QueryTab): RunBlock | null {
    return runBlock({
      connection: this.#host.connection(tab.connectionId),
      removed: tab.removed,
      linkUp: this.#host.linkUp,
    });
  }

  /** The words for the Run button and the palette. */
  blockReason(tab: QueryTab): string | null {
    return this.#block(tab)?.message ?? null;
  }

  #isOpen(tab: QueryTab): boolean {
    return this.#host.findTab(tab.id) === tab;
  }

  /* ---------- the answer to what ran ---------- */

  #onRun(
    run: ResultSet,
    queryId: QueryId,
    binding: RunBinding,
    kind: "started" | "finished" | "cancelled" | "failed" | "expired",
    skipped: boolean,
  ): void {
    const tab = binding.artifactId ? this.#host.findTab(binding.artifactId) : undefined;
    if (tab?.kind === "query") {
      // Rows this window passed over are fetched again when the tab shows them.
      if (binding.version !== null && !skipped) tab.results.set(binding.version, run);
      if (kind === "started" && binding.version !== null && tab.runningQueryId === null) {
        tab.activeVersion = binding.version;
      }
      if (kind !== "started") {
        tab.advanceRun({ kind: "ended", queryId });
        // Before the answer to the run itself, its version is not known yet. That comes back here.
        if (!tab.busy) this.#settleReplaced(tab);
      }
    }
    // News about a query nobody can see is not read out.
    if (!tab || !this.#host.workspace.tabs.find(tab.id)) return;
    if (kind === "finished" && run.summary) {
      const rows = run.summary.rows;
      announcer.say(
        `Query finished. ${rows} ${rows === 1 ? "row" : "rows"} in ${Math.round(run.summary.elapsedMs)} milliseconds.`,
      );
    } else if (kind === "failed" && run.error) {
      announcer.say(`Query failed. ${run.error.message}`, "assertive");
    } else if (kind === "cancelled") {
      announcer.say(
        run.cancelConfirmed
          ? "Query stopped."
          : "Stop requested. The server has not confirmed it yet.",
      );
    } else if (kind === "expired") {
      announcer.say("These results expired. Run the query again.");
    }
  }

  /* ---------- running ---------- */

  async run(tab: QueryTab, override?: RunRequest): Promise<void> {
    if (tab.busy) return;
    const blocked = this.#block(tab);
    if (blocked) {
      tab.runError = blocked;
      announcer.say(blocked.message, "assertive");
      return;
    }
    // Set before the first await, so a second press does not start a second run.
    tab.advanceRun({ kind: "begin" });
    tab.runError = null;
    tab.forgetAnswers();
    try {
      const request =
        override === undefined
          ? await this.#prepare(tab)
          : this.#allBound(tab, override.params)
            ? override
            : null;
      if (!request) return;
      // The run carries its own text. A draft that could not be saved is shown next to the editor.
      if (!override) await tab.editor.save().catch(() => undefined);
      if (isAbandoned(tab.runState) || !this.#isOpen(tab)) return;
      const response = await this.#client.request({
        kind: "runArtifact",
        artifactId: tab.artifactId,
        ...request,
      });
      // The events may have come first, even all of them. Then the tab already has the run.
      const run = tab.results.get(response.version) ?? this.runs.obtain(response.queryId);
      this.runs.bind(response.queryId, {
        artifactId: tab.artifactId,
        version: response.version,
      });
      tab.results.set(response.version, run);
      tab.activeVersion = response.version;
      tab.view = "table";
      tab.explain = { status: "idle" };
      // Stop was pressed, or the tab was closed, before the service had named the query.
      const stop = tab.advanceRun({
        kind: "named",
        queryId: response.queryId,
        ended: run.status !== "running",
      });
      if (stop) await (this.#isOpen(tab) ? this.#stop(tab, stop) : this.cancelQuery(stop));
    } catch (error) {
      tab.runError = toServiceError(error);
      announcer.say(tab.runError.message, "assertive");
    } finally {
      tab.advanceRun({ kind: "abandoned" });
    }
  }

  /**
   * Shows other rows of the table a tab is on. The rows before stay in view until the new ones are
   * here. When they do not come the tab goes back to them, with the reason above. Edited cells
   * would go out of view with their rows, so they are settled first.
   */
  async replaceRows(tab: QueryTab, statement: RunRequest): Promise<void> {
    if (tab.busy) return;
    const { active, activeResult } = tab;
    if (activeResult && activeResult.cells.edits.count > 0) {
      activeResult.cells.error = EDITS_FIRST;
      return;
    }
    const before = { sql: tab.sql, params: tab.params };
    tab.setStatement(statement.sql, statement.params);
    if (active && activeResult?.status === "ready")
      tab.replacing = { version: active.version, ...before };
    await this.run(tab, statement);
    this.#settleReplaced(tab);
  }

  #settleReplaced(tab: QueryTab): void {
    const { replacing, activeResult: run } = tab;
    if (!replacing) return;
    const failed = run?.status === "failed" || run?.status === "cancelled";
    if (tab.runError || (failed && tab.activeVersion !== replacing.version)) {
      tab.runError ??= run?.error ?? null;
      tab.replacing = null;
      tab.activeVersion = replacing.version;
      tab.setStatement(replacing.sql, replacing.params);
    } else if (tab.activeVersion !== replacing.version && run && run.status !== "running") {
      tab.replacing = null;
    }
  }

  /**
   * What Run or Explain sends: the text, caret and values as they are at this moment. Null after
   * telling the person what is missing.
   */
  async #prepare(tab: QueryTab): Promise<RunRequest | null> {
    // Read before anything is awaited, so typing on does not change what was asked for.
    const { sql: text, params: values, caret } = tab;
    const numbered = this.#host.connection(tab.connectionId)?.dialect === "postgres";
    const statementsOf = (sql: string): Promise<readonly LocatedStatement[]> =>
      sql.trim() === "" ? Promise.resolve([]) : tab.editor.statementsOf(sql);
    const chosen = await chooseStatement(text, caret, statementsOf);
    if (chosen?.unclearValues && !numbered) {
      tab.runError = {
        code: "INVALID_REQUEST",
        message:
          "The selection has some of the statement's placeholders, so it is not clear which values belong to it. Select the whole statement.",
        nextAction: "editSql",
      };
      return null;
    }
    if (!chosen) {
      tab.runError = {
        code: "INVALID_REQUEST",
        message: "There is nothing to run. Type a statement first.",
        nextAction: "editSql",
      };
      return null;
    }
    const params = bindingsFor(values, chosen.parameters);
    return this.#allBound(tab, params) ? { sql: chosen.sql, params } : null;
  }

  #allBound(tab: QueryTab, params: readonly QueryParam[]): boolean {
    const missing = params.findIndex((p) => p.value === null);
    tab.missingBindings = missing >= 0;
    if (missing < 0) return true;
    announcer.say(`Parameter ${missing + 1} needs a value before this can run.`, "assertive");
    return false;
  }

  /** The statement that Run would send now, also when values are missing. Null without one. */
  async statementAtCaret(tab: QueryTab): Promise<RunRequest | null> {
    const { sql: text, params, caret } = tab;
    const chosen = await chooseStatement(text, caret, (sql) => tab.editor.statementsOf(sql));
    return chosen && { sql: chosen.sql, params: bindingsFor(params, chosen.parameters) };
  }

  /* ---------- stopping ---------- */

  async cancel(tab: QueryTab): Promise<void> {
    const queryId = tab.advanceRun({ kind: "stop" });
    if (queryId) await this.#stop(tab, queryId);
  }

  async #stop(tab: QueryTab, queryId: QueryId): Promise<void> {
    const run = this.runs.obtain(queryId);
    run.cancelRequested = true;
    try {
      await this.#client.request({ kind: "cancelQuery", queryId });
    } catch (error) {
      run.cancelRequested = false;
      const again = tab.advanceRun({ kind: "stopFailed", queryId });
      if (again) return this.cancelQuery(again);
      tab.runError = toServiceError(error);
    }
  }

  /** For a query nobody can see any more. A failure changes nothing for anyone. */
  async cancelQuery(queryId: QueryId): Promise<void> {
    await this.#client.request({ kind: "cancelQuery", queryId }).catch(() => undefined);
  }

  /**
   * The link to the service was down, so the events of what ran meanwhile are lost. A query that
   * has a stored result by now shows it. Any other is stopped, because this window cannot tell
   * how far it is.
   */
  async settleAfterLostLink(tabs: readonly QueryTab[]): Promise<void> {
    await Promise.all(
      tabs.map(async (tab) => {
        const queryId = tab.runningQueryId;
        if (!queryId) return;
        const { version } = this.runs.binding(queryId);
        this.runs.lose(queryId, {
          code: "DISCONNECTED",
          message: "The link to Mirno was lost while this query ran. Run it again.",
          nextAction: "runAgain",
        });
        tab.advanceRun({ kind: "ended", queryId });
        try {
          const { artifactId } = tab;
          const { artifact } = await this.#client.request({ kind: "getArtifact", artifactId });
          tab.update(artifact);
        } catch (error) {
          tab.runError = toServiceError(error);
        }
        if (version === null || !tab.versions.find((v) => v.version === version)?.result) {
          await this.cancelQuery(queryId);
          return;
        }
        tab.results.delete(version);
        this.ensureResult(tab);
      }),
    );
  }

  /** Runs the exact SQL of a version again on the tab's own target. */
  async runVersionAgain(tab: QueryTab, version: number): Promise<void> {
    const found = tab.versions.find((v) => v.version === version);
    if (!found) return;
    await this.run(tab, { sql: found.sql, params: found.params });
  }

  /* ---------- results ---------- */

  selectVersion(tab: QueryTab, version: number): void {
    tab.replacing = null;
    tab.activeVersion = version;
    tab.runError = null;
    this.ensureResult(tab);
  }

  /** Makes sure the rows of a version are loading, or marks them expired. */
  ensureResult(tab: QueryTab, version = tab.active): void {
    if (!version || tab.results.has(version.version)) return;
    if (!version.result) return;
    const result = new ResultSet();
    if (!version.resultAvailable) {
      result.columns = version.result.columns;
      result.summary = version.result;
      result.status = "expired";
      tab.results.set(version.version, result);
      return;
    }
    const loading = new Latest();
    this.#loading.set(result, loading);
    tab.results.set(version.version, result);
    void loadStoredResult(this.#client, version.result, result, loading.begin());
  }

  /** The whole text of a value that the rows only show the start of. */
  async fullValue(result: ResultSet, row: number, column: number): Promise<string> {
    const { resultId, columns } = result;
    const columnId = columns[column]?.id;
    if (!resultId || columnId === undefined) throw new Error("Run the query again to read it.");
    const response = await this.#client.request({ kind: "getCellValue", resultId, row, columnId });
    return response.value;
  }

  /** Asks where to save every row as a file. Null when the person closed the dialog. */
  async saveResult(result: ResultSet, format: ExportFormat): Promise<SavedFile | null> {
    const { resultId } = result;
    if (!resultId) throw new Error("Run the query again to save its rows.");
    return (await this.#client.request({ kind: "saveResult", resultId, format })).saved;
  }

  /** Stops the page fetches of a tab that leaves the screen. */
  stopLoading(tab: QueryTab): void {
    for (const run of tab.results.values()) {
      this.#loading.get(run)?.invalidate();
    }
  }

  async explain(tab: QueryTab): Promise<void> {
    if (tab.explain.status === "loading") return;
    const asked: ExplainState = { status: "loading" };
    // A run started meanwhile puts the plan away, and a late answer does not bring it back.
    const answer = (state: ExplainState): void => {
      if (tab.explain === asked) tab.explain = state;
    };
    tab.explain = asked;
    try {
      const request = await this.#prepare(tab);
      if (!request) {
        answer({ status: "idle" });
        return;
      }
      const response = await this.#client.request({
        kind: "explainArtifact",
        artifactId: tab.artifactId,
        ...request,
      });
      answer({ status: "ready", plan: response.plan, sql: request.sql });
    } catch (error) {
      answer({ status: "error", error: toServiceError(error) });
    }
  }

  async setChart(tab: QueryTab, version: number, chart: ChartSpec | null): Promise<void> {
    try {
      const response = await this.#client.request({
        kind: "setChart",
        artifactId: tab.artifactId,
        version,
        chart,
      });
      tab.update(response.artifact);
    } catch (error) {
      tab.runError = toServiceError(error);
    }
  }
}
