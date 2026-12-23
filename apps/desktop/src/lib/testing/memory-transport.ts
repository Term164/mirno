import type {
  AccessRequest,
  Artifact,
  ArtifactVersion,
  Catalog,
  Cell,
  ChartSpec,
  Classification,
  Connection,
  ContentStorage,
  Grant,
  Message,
  MessagePart,
  Outcome,
  Project,
  Proposal,
  Provider,
  QueryParam,
  Receipt,
  Request,
  Response,
  ResultColumn,
  SavedQuery,
  ServiceError,
  ServiceEvent,
  StatementSpan,
  Target,
  Thread,
  ThreadSummary,
  Transport,
} from "@mirno/contracts";
import {
  ACTIVITY_COLUMNS,
  accountsDataset,
  activitySample,
  eventsDataset,
  ledgerDataset,
  lumenCatalog,
  signupDataset,
  SIGNUP_SQL,
  type Dataset,
} from "./lumen";

/** Knobs that make timing deterministic in tests and visible in the gallery. */
export interface MemoryOptions {
  /** Delay between streamed batches. */
  streamDelayMs: number;
  /** How long the simulated native confirmation takes. */
  confirmDelayMs: number;
  /** What the person does in the native dialog. */
  confirmChoice: "allow" | "cancel";
  /** Delay between streamed agent words. */
  agentDelayMs: number;
  /** Emit query events before the runArtifact response, as a fast service might. */
  eventsBeforeResponse: boolean;
}

export const defaultMemoryOptions: MemoryOptions = {
  streamDelayMs: 40,
  confirmDelayMs: 400,
  confirmChoice: "allow",
  agentDelayMs: 30,
  eventsBeforeResponse: false,
};

export interface MemorySeed {
  projects: Project[];
  connections: Connection[];
  providers: Provider[];
  threads?: ThreadSummary[];
  messages?: Record<string, Message[]>;
  artifacts?: Artifact[];
  saved?: SavedQuery[];
  grants?: Grant[];
  proposals?: Proposal[];
  receipts?: Receipt[];
  /** Result pages for versions that already ran. */
  results?: Record<string, Cell[][][]>;
}

const PAGE_ROWS = 256;
const MANUAL_MAX_ROWS = 50_000;
const KEEP_RESULTS = 8;

const fail = (
  code: ServiceError["code"],
  message: string,
  nextAction?: ServiceError["nextAction"],
): Outcome => ({
  kind: "error",
  error: nextAction ? { code, message, nextAction } : { code, message },
});

class Failure extends Error {
  constructor(readonly detail: ServiceError) {
    super(detail.message);
  }
}

const sleep = (ms: number) => new Promise<void>((resolve) => setTimeout(resolve, ms));

function utf8Length(text: string): number {
  return new TextEncoder().encode(text).length;
}

/** Splits SQL on semicolons outside strings and comments. Offsets are UTF-8 bytes, like the service. */
export function analyze(sql: string): StatementSpan[] {
  const spans: StatementSpan[] = [];
  let start = -1;
  let quote: string | null = null;
  let params = 0;
  let maxDollar = 0;
  const flush = (end: number) => {
    if (start < 0) return;
    const text = sql.slice(start, end);
    const word = /^[A-Za-z]+/.exec(text.trim())?.[0]?.toLowerCase() ?? "";
    let classification: Classification;
    if (["select", "with", "explain", "values"].includes(word)) {
      classification = { kind: "read", parameters: Math.max(params, maxDollar) };
    } else if (word === "") {
      classification = {
        kind: "rejected",
        error: { code: "SQL_NOT_UNDERSTOOD", message: "Mirno could not read this statement." },
      };
    } else {
      classification = { kind: "write", action: word };
    }
    spans.push({
      start: utf8Length(sql.slice(0, start)),
      end: utf8Length(sql.slice(0, end)),
      classification,
    });
    start = -1;
    params = 0;
    maxDollar = 0;
  };
  for (let k = 0; k < sql.length; k += 1) {
    const ch = sql[k] as string;
    if (quote) {
      if (quote === "--" && ch === "\n") quote = null;
      else if (quote === "/*" && ch === "*" && sql[k + 1] === "/") ((quote = null), (k += 1));
      else if (quote === ch) quote = null;
      continue;
    }
    if (ch === "-" && sql[k + 1] === "-") {
      quote = "--";
      continue;
    }
    if (ch === "/" && sql[k + 1] === "*") {
      quote = "/*";
      continue;
    }
    if (ch === "'" || ch === '"') {
      if (start < 0) start = k;
      quote = ch;
      continue;
    }
    if (ch === ";") {
      flush(k + 1);
      continue;
    }
    if (/\s/.test(ch)) continue;
    if (start < 0) start = k;
    if (ch === "?") params += 1;
    if (ch === "$") {
      const digits = /^\d+/.exec(sql.slice(k + 1))?.[0];
      if (digits) maxDollar = Math.max(maxDollar, Number(digits));
    }
  }
  flush(sql.length);
  return spans;
}

export class MemoryService {
  readonly options: MemoryOptions;
  readonly listeners = new Set<(event: ServiceEvent) => void>();
  contentStorage: ContentStorage = { kind: "kept" };
  projects: Project[];
  connections: Connection[];
  providers: Provider[];
  threads: ThreadSummary[];
  messages: Map<string, Message[]>;
  artifacts: Map<string, Artifact>;
  saved: SavedQuery[];
  grants: Grant[];
  proposals: Proposal[];
  receipts: Receipt[];
  readonly results = new Map<string, Cell[][][]>();
  /** Requests received, for assertions. */
  readonly log: Request[] = [];
  /** Highest number of unacknowledged batches seen, to check the consumer duty. */
  readonly unacknowledged = new Map<string, Set<number>>();
  #next = 0;
  readonly #cancelled = new Set<string>();
  readonly #access = new Map<string, { settle: (allowed: boolean) => void; settled: boolean }>();
  readonly #turns = new Map<string, { stopped: boolean }>();
  readonly #expired = new Set<string>();

  constructor(seed: MemorySeed, options: Partial<MemoryOptions> = {}) {
    this.options = { ...defaultMemoryOptions, ...options };
    this.projects = seed.projects;
    this.connections = seed.connections;
    this.providers = seed.providers;
    this.threads = seed.threads ?? [];
    this.messages = new Map(Object.entries(seed.messages ?? {}));
    this.artifacts = new Map((seed.artifacts ?? []).map((a) => [a.id, a]));
    this.saved = seed.saved ?? [];
    this.grants = seed.grants ?? [];
    this.proposals = seed.proposals ?? [];
    this.receipts = seed.receipts ?? [];
    for (const [key, pages] of Object.entries(seed.results ?? {})) this.results.set(key, pages);
  }

  id(prefix: string): string {
    this.#next += 1;
    return `${prefix}_${this.#next}`;
  }

  emit(event: ServiceEvent): void {
    for (const listener of [...this.listeners]) listener(event);
  }

  expire(resultId: string): void {
    this.#expired.add(resultId);
    this.results.delete(resultId);
  }

  connectionOf(id: string): Connection {
    const found = this.connections.find((c) => c.id === id);
    if (!found)
      throw new Failure({ code: "NOT_FOUND", message: "That connection does not exist." });
    return found;
  }

  targetOf(connection: Connection): Target {
    return {
      projectId: connection.projectId,
      connectionId: connection.id,
      revision: connection.revision,
      database: connection.database,
      ...(connection.schema ? { schema: connection.schema } : {}),
    };
  }

  artifactOf(id: string): Artifact {
    const found = this.artifacts.get(id);
    if (!found) throw new Failure({ code: "NOT_FOUND", message: "That tab no longer exists." });
    return found;
  }

  putArtifact(artifact: Artifact): Artifact {
    this.artifacts.set(artifact.id, artifact);
    this.emit({ kind: "artifact", artifact });
    return artifact;
  }

  createArtifact(
    connectionId: string,
    threadId: string | null,
    title: string,
    sql: string,
    params: QueryParam[],
    copiedFrom: string | null = null,
  ): Artifact {
    const connection = this.connectionOf(connectionId);
    return this.putArtifact({
      id: this.id("art"),
      threadId,
      title,
      target: this.targetOf(connection),
      copiedFrom,
      draftSql: sql,
      draftParams: params,
      versions: [],
      updatedAt: new Date().toISOString(),
    });
  }

  /* ---------- results ---------- */

  datasetFor(connection: Connection, sql: string, params: readonly QueryParam[]): Dataset | "slow" {
    const text = sql.toLowerCase();
    if (/pg_sleep|activity_samples|slow_sign_in/.test(text)) return "slow";
    if (/signup_comparison|previous_week|signups/.test(text)) return signupDataset(connection.id);
    if (/\bfrom\s+(?:core\.)?accounts\b/.test(text)) {
      const data = accountsDataset();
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
    if (/\bfrom\s+(?:core\.)?events\b/.test(text)) return eventsDataset();
    if (/\bfrom\s+(?:core\.)?ledger_entries\b/.test(text)) return ledgerDataset();
    if (/^\s*select\s+1\b/.test(text)) {
      return {
        columns: [{ id: "one", name: "1", type: "int", databaseType: "INTEGER" }],
        rows: [[{ t: "int", v: "1" }]],
      };
    }
    const table = /\bfrom\s+([\w."]+)/.exec(text)?.[1];
    throw new Failure({
      code: "DATABASE_ERROR",
      message: table
        ? `The table ${table.replace(/"/g, "")} does not exist in ${connection.name}.`
        : "The database could not run this statement.",
      nextAction: "editSql",
    });
  }

  async runQuery(
    artifact: Artifact,
    sql: string,
    params: QueryParam[],
  ): Promise<{ queryId: string; version: number }> {
    const connection = this.connectionOf(artifact.target.connectionId);
    if (connection.status.kind !== "connected") {
      throw new Failure({
        code: "DISCONNECTED",
        message: `${connection.name} is not connected.`,
        nextAction: "reconnect",
      });
    }
    const spans = analyze(sql);
    if (spans.length === 0)
      throw new Failure({ code: "INVALID_REQUEST", message: "There is nothing to run." });
    if (spans.length > 1) {
      throw new Failure({
        code: "SQL_MULTIPLE_STATEMENTS",
        message: "Run one statement at a time.",
        nextAction: "editSql",
      });
    }
    const only = spans[0] as StatementSpan;
    if (only.classification.kind === "write") {
      throw new Failure({
        code: "SQL_NOT_READ_ONLY",
        message: `This is a ${only.classification.action.toUpperCase()} statement. This connection runs reads only. Propose a change to review it first.`,
        nextAction: "editSql",
      });
    }
    if (only.classification.kind === "rejected") throw new Failure(only.classification.error);
    if (params.some((p) => p.value === null)) {
      throw new Failure({
        code: "MISSING_BINDING",
        message: "A parameter has no value yet.",
        nextAction: "fillBindings",
      });
    }
    const dataset = this.datasetFor(connection, sql, params);
    const queryId = this.id("qry");
    const resultId = this.id("res");
    const version = artifact.versions.length + 1;
    const created = new Date().toISOString();
    const entry: ArtifactVersion = {
      version,
      sql,
      params,
      chart: null,
      note:
        dataset !== "slow" && /signup|previous_week/i.test(sql)
          ? "07–13 Dec vs 14–20 Dec 2026, UTC"
          : null,
      messageId: null,
      createdAt: created,
      result: null,
      resultAvailable: true,
    };
    const current = this.putArtifact({
      ...artifact,
      versions: [...artifact.versions, entry],
      updatedAt: created,
    });
    const start = () =>
      void this.stream(current.id, version, queryId, resultId, connection, dataset);
    if (this.options.eventsBeforeResponse) start();
    else setTimeout(start, 0);
    return { queryId, version };
  }

  async stream(
    artifactId: string,
    version: number,
    queryId: string,
    resultId: string,
    connection: Connection,
    dataset: Dataset | "slow",
  ): Promise<void> {
    const target = this.targetOf(connection);
    const columns: ResultColumn[] = dataset === "slow" ? ACTIVITY_COLUMNS : dataset.columns;
    const began = Date.now();
    this.emit({
      kind: "query",
      event: { kind: "started", queryId, artifactId, version, target, columns, resultId },
    });
    const pages: Cell[][][] = [];
    this.results.set(resultId, pages);
    while (this.results.size > KEEP_RESULTS) {
      const oldest = this.results.keys().next().value;
      if (oldest !== undefined && oldest !== resultId) this.expire(oldest);
      else break;
    }
    const total = dataset === "slow" ? 1_000_000 : dataset.rows.length;
    const limit = dataset === "slow" ? MANUAL_MAX_ROWS : total;
    let produced = 0;
    let sequence = 0;
    while (produced < limit) {
      if (this.#cancelled.has(queryId)) {
        this.emit({ kind: "query", event: { kind: "cancelled", queryId, confirmed: true } });
        return;
      }
      const count = Math.min(PAGE_ROWS, limit - produced);
      const rows: Cell[][] =
        dataset === "slow"
          ? Array.from({ length: count }, (_, k) => activitySample(produced + k))
          : dataset.rows.slice(produced, produced + count);
      pages.push(rows);
      produced += count;
      const open = this.unacknowledged.get(queryId) ?? new Set<number>();
      open.add(sequence);
      this.unacknowledged.set(queryId, open);
      this.emit({
        kind: "query",
        event: { kind: "batch", queryId, sequence, pageId: `${resultId}:${sequence}`, rows: count },
      });
      sequence += 1;
      if (this.options.streamDelayMs > 0 && dataset === "slow")
        await sleep(this.options.streamDelayMs);
      else await Promise.resolve();
    }
    if (this.#cancelled.has(queryId)) {
      this.emit({ kind: "query", event: { kind: "cancelled", queryId, confirmed: true } });
      return;
    }
    const summary = {
      resultId,
      target,
      columns,
      rows: produced,
      pages: pages.length,
      elapsedMs: dataset === "slow" ? Date.now() - began : 24,
      truncated: dataset === "slow" ? ("rowLimit" as const) : null,
      executedAt: new Date().toISOString(),
    };
    const artifact = this.artifactOf(artifactId);
    this.putArtifact({
      ...artifact,
      versions: artifact.versions.map((v) =>
        v.version === version
          ? {
              ...v,
              result: summary,
              chart:
                dataset !== "slow" && /signup|previous_week/i.test(v.sql) ? signupChart() : v.chart,
            }
          : v,
      ),
    });
    this.emit({ kind: "query", event: { kind: "finished", queryId, summary } });
  }

  cancel(queryId: string): void {
    this.#cancelled.add(queryId);
  }

  /* ---------- access ---------- */

  hasGrant(connectionId: string): boolean {
    const now = Date.now();
    return this.grants.some(
      (g) => g.connectionId === connectionId && !g.revokedAt && Date.parse(g.expiresAt) > now,
    );
  }

  needsGrant(connection: Connection): boolean {
    return connection.environment !== "local" && connection.environment !== "sandbox";
  }

  requestAccess(
    connection: Connection,
    threadId: string,
    providerId: string,
  ): { request: AccessRequest; decision: Promise<boolean> } {
    const provider = this.providers.find((p) => p.id === providerId);
    const request: AccessRequest = {
      id: this.id("acc"),
      actor: { kind: "agent", providerId, threadId },
      target: this.targetOf(connection),
      actions: ["readMetadata", "runQuery"],
      tables: [{ schema: "core", name: "signup_comparison" }],
      reason: "To compare signups by country for the last two complete weeks.",
      providerName: provider?.leavesDevice ? provider.name : null,
      leavesDevice: provider?.leavesDevice ?? false,
    };
    const decision = new Promise<boolean>((resolve) => {
      this.#access.set(request.id, { settle: resolve, settled: false });
    });
    return { request, decision };
  }

  async resolveAccess(
    requestId: string,
    allow: boolean,
    deniedColumns: string[],
  ): Promise<Grant | null> {
    const waiting = this.#access.get(requestId);
    if (!waiting || waiting.settled)
      throw new Failure({ code: "NOT_FOUND", message: "This request was already answered." });
    if (!allow) {
      waiting.settled = true;
      this.emit({
        kind: "agent",
        event: { kind: "accessResolved", requestId, decision: "denied" },
      });
      waiting.settle(false);
      return null;
    }
    if (this.options.confirmDelayMs > 0) await sleep(this.options.confirmDelayMs);
    if (waiting.settled) return null;
    waiting.settled = true;
    if (this.options.confirmChoice === "cancel") {
      this.emit({
        kind: "agent",
        event: { kind: "accessResolved", requestId, decision: "denied" },
      });
      waiting.settle(false);
      return null;
    }
    const pending = this.pendingRequests.get(requestId);
    const connectionId = pending?.target.connectionId ?? "con_lumen_production";
    const created = new Date();
    const grant: Grant = {
      id: this.id("grt"),
      actor: pending?.actor ?? { kind: "person" },
      projectId: pending?.target.projectId ?? "prj_lumen",
      connectionId,
      revision: pending?.target.revision ?? 1,
      actions: pending?.actions ?? ["readMetadata", "runQuery"],
      tables: pending?.tables ?? [],
      deniedColumns,
      createdAt: created.toISOString(),
      expiresAt: new Date(created.getTime() + 3_600_000).toISOString(),
      revokedAt: null,
    };
    this.grants = [...this.grants, grant];
    this.emit({ kind: "grant", grant });
    this.emit({ kind: "agent", event: { kind: "accessResolved", requestId, decision: "allowed" } });
    waiting.settle(true);
    return grant;
  }

  readonly pendingRequests = new Map<string, AccessRequest>();

  /* ---------- agent ---------- */

  async converse(
    threadId: string,
    connectionId: string,
    providerId: string,
    text: string,
  ): Promise<void> {
    const turn = { stopped: false };
    this.#turns.set(threadId, turn);
    const connection = this.connectionOf(connectionId);
    const messageId = this.id("msg");
    const turnId = this.id("turn");
    const parts: MessagePart[] = [];
    const base = { turnId, threadId, messageId };
    const provider = this.providers.find((p) => p.id === providerId);
    const record = (): void => {
      const list = this.messages.get(threadId) ?? [];
      const message: Message = {
        id: messageId,
        threadId,
        role: "agent",
        author: provider?.name ?? providerId,
        target: this.targetOf(connection),
        parts: [...parts],
        createdAt: new Date().toISOString(),
      };
      this.messages.set(threadId, [...list.filter((m) => m.id !== messageId), message]);
    };
    const say = async (words: string): Promise<void> => {
      for (const word of words.split(/(?<=\s)/)) {
        if (turn.stopped) return;
        const last = parts.at(-1);
        if (last?.kind === "text") last.text += word;
        else parts.push({ kind: "text", text: word });
        record();
        this.emit({ kind: "agent", event: { kind: "textDelta", ...base, text: word } });
        if (this.options.agentDelayMs > 0) await sleep(this.options.agentDelayMs);
      }
    };
    const finish = (
      outcome: "completed" | "stopped" | "failed",
      error: ServiceError | null = null,
    ) => {
      record();
      this.emit({ kind: "agent", event: { kind: "turnFinished", ...base, outcome, error } });
      this.#turns.delete(threadId);
    };

    this.emit({ kind: "agent", event: { kind: "turnStarted", ...base, providerId } });
    await sleep(0);
    const wantsSignups = /signup|country|gained|week/i.test(text);
    if (!wantsSignups) {
      await say(
        "This sample project can answer one question well. Ask which country gained the most signups last week.",
      );
      return finish(turn.stopped ? "stopped" : "completed");
    }

    if (this.needsGrant(connection) && !this.hasGrant(connection.id)) {
      const { request, decision } = this.requestAccess(connection, threadId, providerId);
      this.pendingRequests.set(request.id, request);
      parts.push({ kind: "access", request, decision: "pending" });
      record();
      this.emit({ kind: "agent", event: { kind: "accessRequested", ...base, request } });
      const allowed = await Promise.race([
        decision,
        new Promise<boolean>((resolve) => {
          const check = setInterval(() => {
            if (turn.stopped) {
              clearInterval(check);
              resolve(false);
            }
          }, 20);
        }),
      ]);
      const at = parts.findIndex((p) => p.kind === "access" && p.request.id === request.id);
      if (at >= 0)
        parts[at] = { kind: "access", request, decision: allowed ? "allowed" : "denied" };
      if (turn.stopped) return finish("stopped");
      if (!allowed) {
        await say(
          `I cannot read ${connection.name} without access. Allow it, or ask me to use Local.`,
        );
        return finish("completed");
      }
    }

    const readTool = {
      callId: this.id("call"),
      tool: "describe_table",
      summary: "Read 1 view",
      detail: "core.signup_comparison",
    };
    parts.push({ kind: "tool", activity: { ...readTool, state: "running" } });
    this.emit({
      kind: "agent",
      event: { kind: "tool", ...base, activity: { ...readTool, state: "running" } },
    });
    await sleep(this.options.agentDelayMs);
    parts[parts.length - 1] = { kind: "tool", activity: { ...readTool, state: "succeeded" } };
    this.emit({
      kind: "agent",
      event: { kind: "tool", ...base, activity: { ...readTool, state: "succeeded" } },
    });

    const runTool = {
      callId: this.id("call"),
      tool: "run_read_query",
      summary: "Ran 1 query",
      detail: SIGNUP_SQL,
    };
    parts.push({ kind: "tool", activity: { ...runTool, state: "running" } });
    this.emit({
      kind: "agent",
      event: { kind: "tool", ...base, activity: { ...runTool, state: "running" } },
    });
    const artifact = this.createArtifact(connection.id, threadId, "Weekly signups", SIGNUP_SQL, []);
    let queryId = "";
    try {
      ({ queryId } = await this.runQuery(artifact, SIGNUP_SQL, []));
    } catch (error) {
      const detail =
        error instanceof Failure
          ? error.detail
          : { code: "INTERNAL" as const, message: "The query failed." };
      parts[parts.length - 1] = { kind: "tool", activity: { ...runTool, state: "failed" } };
      this.emit({
        kind: "agent",
        event: { kind: "tool", ...base, activity: { ...runTool, state: "failed" } },
      });
      return finish("failed", detail);
    }
    while (!this.#finished.has(queryId)) await sleep(5);
    parts[parts.length - 1] = { kind: "tool", activity: { ...runTool, state: "succeeded" } };
    this.emit({
      kind: "agent",
      event: { kind: "tool", ...base, activity: { ...runTool, state: "succeeded" } },
    });
    const artifactPart: MessagePart = {
      kind: "artifact",
      artifactId: artifact.id,
      version: 1,
      title: "Weekly signups",
    };
    parts.push(artifactPart);
    this.emit({ kind: "agent", event: { kind: "part", ...base, part: artifactPart } });
    const data = signupDataset(connection.id);
    const top = data.rows[0] as Cell[];
    const name = (top[0] as { v: string }).v;
    const before = (top[1] as { v: string }).v;
    const after = (top[2] as { v: string }).v;
    const gain = (top[3] as { v: string }).v;
    await say(`${name} gained ${gain} signups, from ${before} to ${after}. `);
    await say(
      "I compared the last two complete weeks in UTC by absolute change, without deleted or test accounts.",
    );
    finish(turn.stopped ? "stopped" : "completed");
  }

  readonly #finished = new Set<string>();

  watch(): void {
    this.listeners.add((event) => {
      if (
        event.kind === "query" &&
        ["finished", "failed", "cancelled"].includes(event.event.kind)
      ) {
        this.#finished.add(event.event.queryId);
      }
    });
  }

  stopTurn(threadId: string): void {
    const turn = this.#turns.get(threadId);
    if (turn) turn.stopped = true;
  }

  catalog(connection: Connection): Catalog {
    return lumenCatalog(this.targetOf(connection), new Date(Date.now() - 120_000).toISOString());
  }

  /* ---------- requests ---------- */

  async handle(request: Request): Promise<Response> {
    this.log.push(request);
    switch (request.kind) {
      case "bootstrap":
        return {
          kind: "bootstrap",
          appVersion: "0.1.0-fixture",
          contentStorage: this.contentStorage,
          projects: this.projects,
          connections: this.connections,
          providers: this.providers,
        };
      case "connect": {
        const c = this.connectionOf(request.connectionId);
        const next: Connection = {
          ...c,
          status: { kind: "connected", serverVersion: "SQLite 3.46" },
        };
        this.connections = this.connections.map((x) => (x.id === c.id ? next : x));
        this.emit({ kind: "connection", connection: next });
        return { kind: "connect", connection: next };
      }
      case "disconnect": {
        const c = this.connectionOf(request.connectionId);
        const next: Connection = { ...c, status: { kind: "disconnected" } };
        this.connections = this.connections.map((x) => (x.id === c.id ? next : x));
        this.emit({ kind: "connection", connection: next });
        return { kind: "disconnect", connection: next };
      }
      case "setDefaultConnection": {
        const project = this.projects.find((p) => p.id === request.projectId);
        if (!project)
          throw new Failure({ code: "NOT_FOUND", message: "That project does not exist." });
        const next = { ...project, defaultConnectionId: request.connectionId };
        this.projects = this.projects.map((p) => (p.id === project.id ? next : p));
        return { kind: "setDefaultConnection", project: next };
      }
      case "getCatalog":
        return {
          kind: "getCatalog",
          catalog: this.catalog(this.connectionOf(request.connectionId)),
        };
      case "listThreads": {
        const needle = request.search?.toLowerCase();
        return {
          kind: "listThreads",
          threads: this.threads.filter(
            (t) =>
              t.projectId === request.projectId &&
              (!needle || t.title.toLowerCase().includes(needle)),
          ),
        };
      }
      case "createThread": {
        const thread: ThreadSummary = {
          id: this.id("thr"),
          projectId: request.projectId,
          title: request.title ?? "New thread",
          pinned: false,
          updatedAt: new Date().toISOString(),
        };
        this.threads = [...this.threads, thread];
        this.messages.set(thread.id, []);
        return { kind: "createThread", thread };
      }
      case "getThread": {
        const summary = this.threads.find((t) => t.id === request.threadId);
        if (!summary)
          throw new Failure({ code: "NOT_FOUND", message: "That thread does not exist." });
        const artifactIds = [...this.artifacts.values()]
          .filter((a) => a.threadId === summary.id)
          .map((a) => a.id);
        const thread: Thread = {
          summary,
          messages: this.messages.get(summary.id) ?? [],
          artifactIds,
        };
        return { kind: "getThread", thread };
      }
      case "updateThread": {
        const found = this.threads.find((t) => t.id === request.threadId);
        if (!found)
          throw new Failure({ code: "NOT_FOUND", message: "That thread does not exist." });
        const next = {
          ...found,
          title: request.title ?? found.title,
          pinned: request.pinned ?? found.pinned,
        };
        this.threads = this.threads.map((t) => (t.id === found.id ? next : t));
        this.emit({ kind: "thread", thread: next });
        return { kind: "updateThread", thread: next };
      }
      case "deleteThread":
        this.threads = this.threads.filter((t) => t.id !== request.threadId);
        return { kind: "deleteThread" };
      case "listArtifacts":
        return {
          kind: "listArtifacts",
          artifacts: [...this.artifacts.values()].filter(
            (a) => a.target.projectId === request.projectId,
          ),
        };
      case "getArtifact":
        return { kind: "getArtifact", artifact: this.artifactOf(request.artifactId) };
      case "createArtifact": {
        const artifact = this.createArtifact(
          request.connectionId,
          request.threadId,
          request.title,
          request.sql,
          request.params,
        );
        return { kind: "createArtifact", artifact };
      }
      case "updateDraft": {
        const artifact = this.artifactOf(request.artifactId);
        const next = {
          ...artifact,
          title: request.title ?? artifact.title,
          draftSql: request.sql,
          draftParams: request.params,
        };
        this.artifacts.set(next.id, next);
        return { kind: "updateDraft", artifact: next };
      }
      case "setChart": {
        const artifact = this.artifactOf(request.artifactId);
        const next = {
          ...artifact,
          versions: artifact.versions.map((v) =>
            v.version === request.version ? { ...v, chart: request.chart } : v,
          ),
        };
        this.artifacts.set(next.id, next);
        return { kind: "setChart", artifact: next };
      }
      case "copyArtifact": {
        const source = this.artifactOf(request.artifactId);
        const copy = this.createArtifact(
          request.connectionId,
          source.threadId,
          source.title,
          source.draftSql,
          source.draftParams,
          source.target.connectionId,
        );
        return { kind: "copyArtifact", artifact: copy };
      }
      case "closeArtifact":
        return { kind: "closeArtifact" };
      case "analyzeSql":
        return { kind: "analyzeSql", statements: analyze(request.sql) };
      case "runArtifact": {
        const artifact = this.artifactOf(request.artifactId);
        const { queryId, version } = await this.runQuery(artifact, request.sql, request.params);
        return { kind: "runArtifact", queryId, version };
      }
      case "cancelQuery":
        this.cancel(request.queryId);
        return { kind: "cancelQuery" };
      case "acknowledgeBatch":
        this.unacknowledged.get(request.queryId)?.delete(request.sequence);
        return { kind: "acknowledgeBatch" };
      case "getPage": {
        const pages = this.results.get(request.resultId);
        if (!pages)
          throw new Failure({
            code: "RESULT_EXPIRED",
            message: "These rows are no longer kept. Run the query again.",
            nextAction: "runAgain",
          });
        const rows = pages[request.sequence];
        if (!rows) throw new Failure({ code: "NOT_FOUND", message: "That page does not exist." });
        const firstRow = pages.slice(0, request.sequence).reduce((sum, p) => sum + p.length, 0);
        return {
          kind: "getPage",
          page: { resultId: request.resultId, sequence: request.sequence, firstRow, rows },
        };
      }
      case "explainArtifact": {
        const artifact = this.artifactOf(request.artifactId);
        const connection = this.connectionOf(artifact.target.connectionId);
        return {
          kind: "explainArtifact",
          plan: {
            target: this.targetOf(connection),
            nodes: [
              {
                label: "SCAN signup_comparison",
                detail: "USING covering index",
                estimatedCost: null,
                estimatedRows: 3,
                children: [],
              },
              {
                label: "USE TEMP B-TREE FOR ORDER BY",
                detail: null,
                estimatedCost: null,
                estimatedRows: null,
                children: [],
              },
            ],
            raw: "SCAN signup_comparison\nUSE TEMP B-TREE FOR ORDER BY",
            caveats: ["This is a plan estimate. The query was not run and nothing was measured."],
          },
        };
      }
      case "listSavedQueries":
        return { kind: "listSavedQueries", savedQueries: this.saved };
      case "saveQuery": {
        const artifact = this.artifactOf(request.artifactId);
        const savedQuery: SavedQuery = {
          id: this.id("sav"),
          title: request.title,
          sql: artifact.draftSql,
          target: artifact.target,
          updatedAt: new Date().toISOString(),
        };
        this.saved = [...this.saved, savedQuery];
        return { kind: "saveQuery", savedQuery };
      }
      case "deleteSavedQuery":
        this.saved = this.saved.filter((s) => s.id !== request.savedQueryId);
        return { kind: "deleteSavedQuery" };
      case "listProviders":
        return { kind: "listProviders", providers: this.providers };
      case "sendPrompt": {
        const thread = this.threads.find((t) => t.id === request.threadId);
        if (!thread)
          throw new Failure({ code: "NOT_FOUND", message: "That thread does not exist." });
        const connection = this.connectionOf(request.connectionId);
        const message: Message = {
          id: this.id("msg"),
          threadId: thread.id,
          role: "user",
          author: null,
          target: this.targetOf(connection),
          parts: [{ kind: "text", text: request.text }],
          createdAt: new Date().toISOString(),
        };
        this.messages.set(thread.id, [...(this.messages.get(thread.id) ?? []), message]);
        if (thread.title === "New thread") {
          const renamed = {
            ...thread,
            title: request.text.slice(0, 48),
            updatedAt: new Date().toISOString(),
          };
          this.threads = this.threads.map((t) => (t.id === thread.id ? renamed : t));
          this.emit({ kind: "thread", thread: renamed });
        }
        setTimeout(
          () =>
            void this.converse(thread.id, request.connectionId, request.providerId, request.text),
          0,
        );
        return { kind: "sendPrompt", message };
      }
      case "stopTurn":
        this.stopTurn(request.threadId);
        return { kind: "stopTurn" };
      case "resolveAccess": {
        const grant = await this.resolveAccess(
          request.accessRequestId,
          request.allow,
          request.deniedColumns,
        );
        return { kind: "resolveAccess", grant };
      }
      case "listGrants":
        return {
          kind: "listGrants",
          grants: this.grants.filter((g) => g.projectId === request.projectId),
        };
      case "revokeGrant": {
        const found = this.grants.find((g) => g.id === request.grantId);
        if (!found) throw new Failure({ code: "NOT_FOUND", message: "That grant does not exist." });
        const next = { ...found, revokedAt: new Date().toISOString() };
        this.grants = this.grants.map((g) => (g.id === found.id ? next : g));
        this.emit({ kind: "grant", grant: next });
        return { kind: "revokeGrant", grant: next };
      }
      case "listProposals":
        return { kind: "listProposals", proposals: this.proposals };
      case "getProposal": {
        const found = this.proposals.find((p) => p.id === request.proposalId);
        if (!found)
          throw new Failure({ code: "NOT_FOUND", message: "That proposal does not exist." });
        return { kind: "getProposal", proposal: found };
      }
      case "discardProposal": {
        const found = this.proposals.find((p) => p.id === request.proposalId);
        if (!found)
          throw new Failure({ code: "NOT_FOUND", message: "That proposal does not exist." });
        const next = { ...found, state: { kind: "discarded" as const } };
        this.proposals = this.proposals.map((p) => (p.id === found.id ? next : p));
        this.emit({ kind: "proposal", proposal: next });
        return { kind: "discardProposal", proposal: next };
      }
      case "copyProposal": {
        const found = this.proposals.find((p) => p.id === request.proposalId);
        if (!found)
          throw new Failure({ code: "NOT_FOUND", message: "That proposal does not exist." });
        const connection = this.connectionOf(request.connectionId);
        const copy: Proposal = {
          ...found,
          id: this.id("prp"),
          target: this.targetOf(connection),
          state: { kind: "draft" },
          createdAt: new Date().toISOString(),
        };
        this.proposals = [...this.proposals, copy];
        return { kind: "copyProposal", proposal: copy };
      }
      case "openReview":
        return { kind: "openReview" };
      case "listReceipts":
        return { kind: "listReceipts", receipts: this.receipts };
      case "openSetup":
        return { kind: "openSetup" };
    }
  }
}

function signupChart(): ChartSpec {
  return {
    chart: "bar",
    xColumnId: "country",
    yColumnId: "gain",
    title: "Signup gain by country",
    measure: "Absolute change in signups, two complete weeks in UTC",
  };
}

export interface MemoryTransport extends Transport {
  readonly service: MemoryService;
}

export function createMemoryTransport(
  seed: MemorySeed,
  options: Partial<MemoryOptions> = {},
): MemoryTransport {
  const service = new MemoryService(seed, options);
  service.watch();
  return {
    service,
    async send(request: Request): Promise<Outcome> {
      try {
        return { kind: "ok", response: await service.handle(request) };
      } catch (error) {
        if (error instanceof Failure) return { kind: "error", error: error.detail };
        return fail("INTERNAL", "The in-memory service failed.");
      }
    },
    async subscribe(listener) {
      service.listeners.add(listener);
      return () => {
        service.listeners.delete(listener);
      };
    },
  };
}
