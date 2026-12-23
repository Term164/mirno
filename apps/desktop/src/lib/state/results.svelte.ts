import {
  MirnoError,
  assertNever,
  toServiceError,
  type ArtifactId,
  type MirnoClient,
  type QueryEvent,
  type QueryId,
  type ResultColumn,
  type ResultEditing,
  type ResultId,
  type ResultSummary,
  type ServiceError,
  type Target,
} from "@mirno/contracts";
import { CellEdits, PagedRows } from "@mirno/views";
import type { Ticket } from "./latest";

export type ResultStatus = "loading" | "running" | "ready" | "cancelled" | "failed" | "expired";

/** Rows and state of one result, whether it is streaming in or fetched later. */
export class ResultSet {
  readonly rows = new PagedRows();
  columns = $state.raw<ResultColumn[]>([]);
  status = $state<ResultStatus>("running");
  summary = $state.raw<ResultSummary | null>(null);
  error = $state.raw<ServiceError | null>(null);
  /** False when a cancel could not be confirmed by the server. */
  cancelConfirmed = $state(true);
  cancelRequested = $state(false);
  resultId: ResultId | null = null;
  target: Target | null = null;
  startedAtMs = performance.now();
  /** Whether its cells can be edited. `null` until the service was asked and answered. */
  editing = $state.raw<ResultEditing | null>(null);
  /** Cells a person edited. They are kept nowhere else until they are proposed as a change. */
  readonly edits = new CellEdits();
  editError = $state.raw<ServiceError | null>(null);
  /** The edits are on their way to the service. */
  proposing = $state(false);

  get running(): boolean {
    return this.status === "running";
  }

  discardEdits(): void {
    this.edits.clear();
    this.editError = null;
  }
}

/**
 * How far a run has come. `waiting` has seen no `started` yet. `closing` has its last event, and the
 * page fetches before it are still draining. `done` will change nothing any more.
 */
type RunPhase = "waiting" | "streaming" | "closing" | "done";

/** What the event protocol keeps for one run. The view of the run is its `ResultSet`. */
class RunFeed {
  phase: RunPhase = "waiting";
  /** Streaming order is kept by chaining page fetches. */
  chain: Promise<void> = Promise.resolve();
  /** Events that arrived before the query announced itself. */
  buffer: QueryEvent[] = [];
  /** Rows were passed over because no tab showed them. The service still has them. */
  skipped = false;

  /** The last event came, or the run was lost. */
  get closed(): boolean {
    return this.phase === "closing" || this.phase === "done";
  }
}

const ROWS_NOT_LOADED = "Rows could not be loaded.";

export interface RunBinding {
  artifactId: ArtifactId | null;
  version: number | null;
}

export type RunListener = (
  run: ResultSet,
  queryId: QueryId,
  binding: RunBinding,
  kind: "started" | "finished" | "cancelled" | "failed" | "expired",
  /** Rows were passed over because no tab showed them. The service still has them. */
  skipped: boolean,
) => void;

/**
 * Turns the ordered query events into result sets. For every batch the consumer fetches the page and
 * then acknowledges it, one at a time, so the service never sees more than one unacknowledged batch
 * from this window. Rows of a query that no tab shows are acknowledged without being fetched, so the
 * query is not held up. A result that expires mid-stream is marked expired, not failed.
 */
export class QueryRuns {
  readonly #client: MirnoClient;
  readonly #runs = new Map<QueryId, ResultSet>();
  readonly #feeds = new Map<QueryId, RunFeed>();
  readonly #bindings = new Map<QueryId, RunBinding>();
  readonly #listener: RunListener;
  readonly #shown: (binding: RunBinding) => boolean;

  constructor(client: MirnoClient, listener: RunListener, shown: (binding: RunBinding) => boolean) {
    this.#client = client;
    this.#shown = shown;
    this.#listener = listener;
  }

  /** Finds the run for a query, creating an empty one if events or the run response arrive first. */
  obtain(queryId: QueryId): ResultSet {
    let run = this.#runs.get(queryId);
    if (!run) {
      run = new ResultSet();
      this.#runs.set(queryId, run);
      this.#feeds.set(queryId, new RunFeed());
      this.#bindings.set(queryId, { artifactId: null, version: null });
    }
    return run;
  }

  binding(queryId: QueryId): RunBinding {
    return this.#bindings.get(queryId) ?? { artifactId: null, version: null };
  }

  /** Gives a run its place. A run that already has one and has ended is not followed any more. */
  bind(queryId: QueryId, binding: Partial<RunBinding>): void {
    if (!this.#runs.has(queryId)) return;
    const current = this.binding(queryId);
    this.#bindings.set(queryId, {
      artifactId: binding.artifactId ?? current.artifactId,
      version: binding.version ?? current.version,
    });
    this.#release(queryId);
  }

  /** Ends a run whose events were missed. Whatever still arrives for it changes nothing. */
  lose(queryId: QueryId, error: ServiceError): void {
    const run = this.#runs.get(queryId);
    const feed = this.#feeds.get(queryId);
    if (!run || !feed || feed.closed) return;
    feed.phase = "done";
    run.status = "failed";
    run.error = error;
    this.#release(queryId);
  }

  /** Lets go of a run that has ended and has a place. From then on its tab alone keeps the rows. */
  #release(queryId: QueryId): void {
    if (this.#feeds.get(queryId)?.phase !== "done") return;
    const { artifactId, version } = this.binding(queryId);
    if (artifactId === null || version === null) return;
    this.#runs.delete(queryId);
    this.#feeds.delete(queryId);
    this.#bindings.delete(queryId);
  }

  #listen(run: ResultSet, feed: RunFeed, queryId: QueryId, kind: Parameters<RunListener>[3]): void {
    this.#listener(run, queryId, this.binding(queryId), kind, feed.skipped);
  }

  handle(event: QueryEvent): void {
    const run = this.obtain(event.queryId);
    const feed = this.#feeds.get(event.queryId)!;
    if (event.kind === "started") {
      this.#start(run, feed, event);
      return;
    }
    if (feed.phase === "waiting") {
      // A query can fail or be cancelled before it ever starts. Anything else waits for `started`.
      if (event.kind === "failed" || event.kind === "cancelled") this.#terminal(run, feed, event);
      else feed.buffer.push(event);
      return;
    }
    this.#apply(run, feed, event);
  }

  #start(run: ResultSet, feed: RunFeed, event: Extract<QueryEvent, { kind: "started" }>): void {
    if (feed.phase !== "waiting") return;
    feed.phase = "streaming";
    run.columns = event.columns;
    run.resultId = event.resultId;
    run.target = event.target;
    run.status = "running";
    this.bind(event.queryId, { artifactId: event.artifactId, version: event.version });
    this.#listen(run, feed, event.queryId, "started");
    const queued = feed.buffer;
    feed.buffer = [];
    for (const next of queued) this.#apply(run, feed, next);
  }

  #apply(run: ResultSet, feed: RunFeed, event: QueryEvent): void {
    switch (event.kind) {
      case "batch":
        this.#consume(run, feed, event);
        break;
      case "finished":
      case "cancelled":
      case "failed":
        this.#terminal(run, feed, event);
        break;
      case "started":
        break;
      default:
        assertNever(event, "query event");
    }
  }

  #consume(run: ResultSet, feed: RunFeed, event: Extract<QueryEvent, { kind: "batch" }>): void {
    feed.chain = feed.chain.then(async () => {
      if (run.status === "expired" || run.status === "failed") return;
      const resultId = run.resultId;
      if (!resultId) return;
      // One missing page makes the rest useless here, so a skipped run stays skipped.
      if (!feed.skipped && !this.#shown(this.binding(event.queryId))) {
        feed.skipped = true;
        run.rows.clear();
      }
      if (!feed.skipped) {
        try {
          const response = await this.#client.request({
            kind: "getPage",
            resultId,
            sequence: event.sequence,
          });
          run.rows.addPage(response.page);
        } catch (error) {
          this.#expireOrFail(run, feed, event.queryId, error);
          return;
        }
      }
      try {
        await this.#client.request({
          kind: "acknowledgeBatch",
          queryId: event.queryId,
          sequence: event.sequence,
        });
      } catch (error) {
        // A late acknowledgement for a finished or expired query is harmless.
        if (
          !(error instanceof MirnoError) ||
          !["RESULT_EXPIRED", "NOT_FOUND", "CANCELLED"].includes(error.detail.code)
        ) {
          this.#expireOrFail(run, feed, event.queryId, error);
        }
      }
    });
  }

  #expireOrFail(run: ResultSet, feed: RunFeed, queryId: QueryId, error: unknown): void {
    const detail = toServiceError(error, ROWS_NOT_LOADED);
    if (detail.code === "RESULT_EXPIRED") {
      run.status = "expired";
      run.error = detail;
      this.#listen(run, feed, queryId, "expired");
      return;
    }
    run.status = "failed";
    run.error = detail;
    this.#listen(run, feed, queryId, "failed");
  }

  #terminal(
    run: ResultSet,
    feed: RunFeed,
    event: Extract<QueryEvent, { kind: "finished" | "cancelled" | "failed" }>,
  ): void {
    if (feed.closed) return;
    feed.phase = "closing";
    const queryId = event.queryId;
    const settle = (): void => {
      if (run.status === "expired" || (run.status === "failed" && event.kind !== "failed")) return;
      if (event.kind === "finished") {
        run.summary = event.summary;
        run.columns = event.summary.columns.length > 0 ? event.summary.columns : run.columns;
        run.rows.setTotal(event.summary.rows);
        run.status = "ready";
        this.#listen(run, feed, queryId, "finished");
      } else if (event.kind === "cancelled") {
        run.status = "cancelled";
        run.cancelConfirmed = event.confirmed;
        this.#listen(run, feed, queryId, "cancelled");
      } else {
        run.status = "failed";
        run.error = event.error;
        this.#listen(run, feed, queryId, "failed");
      }
    };
    feed.chain = feed.chain.then(() => {
      settle();
      feed.phase = "done";
      this.#release(queryId);
    });
  }
}

/** Fetches a stored result page by page. Used when a past version is opened. */
export async function loadStoredResult(
  client: MirnoClient,
  summary: ResultSummary,
  into: ResultSet,
  wanted: Ticket,
): Promise<void> {
  into.columns = summary.columns;
  into.summary = summary;
  into.resultId = summary.resultId;
  into.target = summary.target;
  into.status = "loading";
  into.rows.setTotal(summary.rows);
  try {
    for (let sequence = 0; sequence < summary.pages; sequence += 1) {
      if (!wanted()) return;
      const response = await client.request({
        kind: "getPage",
        resultId: summary.resultId,
        sequence,
      });
      into.rows.addPage(response.page);
    }
    into.status = "ready";
  } catch (error) {
    const detail = toServiceError(error, ROWS_NOT_LOADED);
    into.error = detail;
    into.status = detail.code === "RESULT_EXPIRED" ? "expired" : "failed";
  }
}
