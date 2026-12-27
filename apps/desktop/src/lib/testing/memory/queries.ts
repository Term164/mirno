import {
  defaults,
  type Artifact,
  type ArtifactVersion,
  type Cell,
  type ChartSpec,
  type Connection,
  type QueryParam,
  type ResultColumn,
  type ServiceError,
  type StatementSpan,
} from "@mirno/contracts";
import {
  ACTIVITY_COLUMNS,
  accountsDataset,
  activitySample,
  eventsDataset,
  ledgerDataset,
  signupDataset,
  type Dataset,
} from "../lumen";
import { readLook, type TableLook } from "../../table-look";
import { analyze } from "./analyze";
import { tableOf } from "./edits";
import { rowsWith } from "./follow";
import { disconnected, Failure, sleep } from "./failure";
import type { MemoryState } from "./state";

const SIGNUP_TEXT = /signup|previous_week/i;

function signupChart(): ChartSpec {
  return {
    chart: "bar",
    xColumnId: "country",
    yColumnId: "gain",
    title: "Signup gain by country",
    measure: "Absolute change in signups, two complete weeks in UTC",
  };
}

/** What a database gives for a look at a table. */
function rowsOf({ filter, order, offset, limit }: TableLook, data: Dataset): Cell[][] {
  const at = (name: string): number => data.columns.findIndex((column) => column.name === name);
  const textOf = (cell: Cell | undefined): string =>
    cell && "v" in cell ? String(cell.v).toLowerCase() : "";
  let { rows } = data;
  if (filter) {
    const { column } = filter;
    const wanted = filter.text.toLowerCase();
    rows = rows.filter((row) =>
      (column === null ? row : [row[at(column)]]).some((cell) => textOf(cell).includes(wanted)),
    );
  }
  if (order) {
    const col = at(order.column);
    const sign = order.direction === "asc" ? 1 : -1;
    rows = rows.toSorted(
      (a, b) => sign * textOf(a[col]).localeCompare(textOf(b[col]), "en", { numeric: true }),
    );
  }
  return rows.slice(offset, offset + limit);
}

/** Runs read statements against the synthetic datasets and streams them the way the service does. */
const isRefusal = (value: Dataset | "slow" | ServiceError): value is ServiceError =>
  typeof value === "object" && "code" in value;

export class QueryEngine {
  /** Batches the consumer has not acknowledged yet, to check the consumer duty. */
  readonly unacknowledged = new Map<string, Set<number>>();
  readonly #state: MemoryState;
  readonly #cancelled = new Set<string>();
  readonly #finished = new Set<string>();

  constructor(state: MemoryState) {
    this.#state = state;
    state.listeners.add((event) => {
      if (event.kind !== "query") return;
      const { kind, queryId } = event.event;
      if (kind === "finished" || kind === "failed" || kind === "cancelled")
        this.#finished.add(queryId);
    });
  }

  cancel(queryId: string): void {
    this.#cancelled.add(queryId);
  }

  /** Resolves once the query has reached an end, however it got there. */
  async untilEnded(queryId: string): Promise<void> {
    while (!this.#finished.has(queryId)) await sleep(5);
  }

  datasetFor(connection: Connection, sql: string, params: readonly QueryParam[]): Dataset | "slow" {
    const data = this.#everyRow(connection, sql, params);
    const shown = readLook(connection.dialect, this.#state.tables, { sql, params });
    return shown && data !== "slow" ? { ...data, rows: rowsOf(shown.look, data) } : data;
  }

  #everyRow(connection: Connection, sql: string, params: readonly QueryParam[]): Dataset | "slow" {
    const followed = this.#state.statements.get(sql.trim());
    if (followed) return rowsWith(this.#state, followed);
    const text = sql.toLowerCase();
    if (/pg_sleep|activity_samples|slow_sign_in/.test(text)) return "slow";
    if (/signup_comparison|previous_week|signups/.test(text)) return signupDataset(connection.id);
    // A name may be quoted, as the first look at a table from the Explorer writes it.
    const from = (table: string): RegExp => new RegExp(`\\bfrom\\s+(?:"?core"?\\.)?"?${table}\\b`);
    if (from("accounts").test(text)) {
      const data = accountsDataset(this.#state.options.accountRows);
      const country = params[0]?.value;
      if (country && country.t === "text" && /country\s*=\s*[?$]/.test(text)) {
        const at = data.columns.findIndex((c) => c.id === "country");
        return {
          ...data,
          rows: data.rows.filter((r) => (r[at] as Cell & { v?: string }).v === country.v),
        };
      }
      return data;
    }
    if (from("events").test(text)) return eventsDataset();
    if (from("ledger_entries").test(text)) return ledgerDataset();
    if (/^\s*select\s+1\b/.test(text)) {
      return {
        columns: [{ id: "one", name: "1", type: "int", databaseType: "INTEGER" }],
        rows: [[{ t: "int", v: "1" }]],
      };
    }
    const known = this.#state.ownTables ? tableOf(this.#state, sql) : null;
    if (known) return rowsWith(this.#state, { table: known, values: [] });
    const table = /\bfrom\s+([\w."]+)/.exec(text)?.[1];
    throw new Failure({
      code: "DATABASE_ERROR",
      message: table
        ? `The table ${table.replace(/"/g, "")} does not exist in ${connection.name}.`
        : "The database could not run this statement.",
      nextAction: "editSql",
    });
  }

  /** The rows to stream, or the error the database gives for a statement it cannot run. */
  #datasetOrRefusal(
    connection: Connection,
    sql: string,
    params: QueryParam[],
  ): Dataset | "slow" | ServiceError {
    if (connection.status.kind !== "connected") {
      return disconnected(connection);
    }
    try {
      return this.datasetFor(connection, sql, params);
    } catch (error) {
      if (error instanceof Failure) return error.detail;
      throw error;
    }
  }

  async runQuery(
    artifact: Artifact,
    sql: string,
    params: QueryParam[],
    /** What the agent worked out, for a statement these datasets cannot answer. */
    made: Dataset | null = null,
  ): Promise<{ queryId: string; version: number }> {
    const state = this.#state;
    const connection = state.connectionOf(artifact.target.connectionId);
    const spans = analyze(sql);
    if (spans.length === 0)
      throw new Failure({
        code: "SQL_NOT_UNDERSTOOD",
        message: "There is no SQL statement to check.",
        nextAction: "editSql",
      });
    if (spans.length > 1) {
      throw new Failure({
        code: "SQL_MULTIPLE_STATEMENTS",
        message: "Only one statement can run at a time. This text has more than one.",
        nextAction: "editSql",
      });
    }
    const only = spans[0] as StatementSpan;
    if (only.classification.kind === "write") {
      throw new Failure({
        code: "SQL_NOT_READ_ONLY",
        message: `${only.classification.action.toUpperCase()} statements are not reads, so the statement was refused.`,
        nextAction: "editSql",
      });
    }
    if (only.classification.kind === "rejected") throw new Failure(only.classification.error);
    if (params.some((p) => p.value === null)) {
      throw new Failure({
        code: "MISSING_BINDING",
        message: "Fill in a value for every placeholder before running.",
        nextAction: "fillBindings",
      });
    }
    const dataset = made ?? this.#datasetOrRefusal(connection, sql, params);
    const queryId = state.id("qry");
    const resultId = state.id("res");
    const version = artifact.versions.length + 1;
    const created = new Date().toISOString();
    const entry: ArtifactVersion = {
      version,
      sql,
      params,
      chart: null,
      note:
        !isRefusal(dataset) && dataset !== "slow" && SIGNUP_TEXT.test(sql)
          ? "07–13 Dec vs 14–20 Dec 2026, UTC"
          : null,
      messageId: null,
      author: null,
      createdAt: created,
      result: null,
      resultAvailable: true,
    };
    const current = state.putArtifact({
      ...artifact,
      versions: [...artifact.versions, entry],
      updatedAt: created,
    });
    // The request is accepted and a refusal at run time arrives as an event, as it does from the
    // real service. Only a statement that cannot be run at all is refused in the response.
    const start = () =>
      isRefusal(dataset)
        ? state.emit({ kind: "query", event: { kind: "failed", queryId, error: dataset } })
        : void this.#stream(current.id, version, queryId, resultId, connection, dataset);
    if (state.options.eventsBeforeResponse) start();
    else setTimeout(start, 0);
    return { queryId, version };
  }

  async #stream(
    artifactId: string,
    version: number,
    queryId: string,
    resultId: string,
    connection: Connection,
    dataset: Dataset | "slow",
  ): Promise<void> {
    const state = this.#state;
    const slow = dataset === "slow";
    const target = state.targetOf(connection);
    const columns: ResultColumn[] = slow ? ACTIVITY_COLUMNS : dataset.columns;
    const began = Date.now();
    state.emit({
      kind: "query",
      event: { kind: "started", queryId, artifactId, version, target, columns, resultId },
    });
    const pages: Cell[][][] = [];
    state.results.set(resultId, pages);
    while (state.results.size > defaults.memoryService.resultsKept) {
      const oldest = state.results.keys().next().value;
      if (oldest !== undefined && oldest !== resultId) state.expire(oldest);
      else break;
    }
    const total = slow ? defaults.memoryService.slowResultRows : dataset.rows.length;
    const limit = slow ? defaults.limits.manual.maxRows : total;
    const pageRows = defaults.limits.batch.maxRows;
    const cancelled = () => {
      state.emit({ kind: "query", event: { kind: "cancelled", queryId, confirmed: true } });
    };
    let produced = 0;
    let sequence = 0;
    while (produced < limit) {
      if (this.#cancelled.has(queryId)) return cancelled();
      const count = Math.min(pageRows, limit - produced);
      const rows: Cell[][] = slow
        ? Array.from({ length: count }, (_, k) => activitySample(produced + k))
        : dataset.rows.slice(produced, produced + count);
      pages.push(rows);
      produced += count;
      const open = this.unacknowledged.get(queryId) ?? new Set<number>();
      open.add(sequence);
      this.unacknowledged.set(queryId, open);
      state.emit({
        kind: "query",
        event: { kind: "batch", queryId, sequence, pageId: `${resultId}:${sequence}`, rows: count },
      });
      sequence += 1;
      if (state.options.streamDelayMs > 0 && slow) await sleep(state.options.streamDelayMs);
      else await Promise.resolve();
    }
    if (this.#cancelled.has(queryId)) return cancelled();
    const summary = {
      resultId,
      target,
      columns,
      rows: produced,
      pages: pages.length,
      elapsedMs: slow ? Date.now() - began : defaults.memoryService.answerTimeMs,
      truncated: slow ? ("rowLimit" as const) : null,
      executedAt: new Date().toISOString(),
    };
    const artifact = state.artifactOf(artifactId);
    state.putArtifact({
      ...artifact,
      versions: artifact.versions.map((v) =>
        v.version === version
          ? {
              ...v,
              result: summary,
              chart: !slow && SIGNUP_TEXT.test(v.sql) ? signupChart() : v.chart,
            }
          : v,
      ),
    });
    state.emit({ kind: "query", event: { kind: "finished", queryId, summary } });
  }
}
