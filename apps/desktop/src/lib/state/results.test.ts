import {
  MirnoClient,
  MirnoError,
  type Cell,
  type Outcome,
  type QueryEvent,
  type Request,
  type ResultColumn,
  type ServiceEvent,
  type Transport,
} from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { until, settle as quiet } from "../testing/wait";
import { QueryRuns, type ResultSet } from "./results.svelte";

const target = { projectId: "p", connectionId: "c", revision: 1, database: "d" };
const columns: ResultColumn[] = [{ id: "n", name: "n", type: "int", databaseType: "INTEGER" }];
const row = (n: number): Cell[] => [{ t: "int", v: String(n) }];

interface Script {
  /** Throw this for getPage on the given sequence. */
  failPage?: { sequence: number; code: "RESULT_EXPIRED" | "INTERNAL" };
  failAck?: boolean;
}

/** A transport that records every request, so the order of getPage and acknowledgeBatch can be checked. */
function scripted(script: Script = {}) {
  const log: string[] = [];
  let inFlight = 0;
  let maxInFlight = 0;
  const transport: Transport = {
    async send(request: Request): Promise<Outcome> {
      if (request.kind === "getPage") {
        log.push(`getPage:${request.sequence}`);
        inFlight += 1;
        maxInFlight = Math.max(maxInFlight, inFlight);
        await new Promise((r) => setTimeout(r, request.sequence === 0 ? 8 : 1));
        inFlight -= 1;
        if (script.failPage?.sequence === request.sequence) {
          return { kind: "error", error: { code: script.failPage.code, message: "gone" } };
        }
        return {
          kind: "ok",
          response: {
            kind: "getPage",
            page: {
              resultId: request.resultId,
              sequence: request.sequence,
              firstRow: request.sequence * 2,
              rows: [row(request.sequence * 2), row(request.sequence * 2 + 1)],
            },
          },
        };
      }
      if (request.kind === "acknowledgeBatch") {
        log.push(`ack:${request.sequence}`);
        if (script.failAck)
          return { kind: "error", error: { code: "RESULT_EXPIRED", message: "late" } };
        return { kind: "ok", response: { kind: "acknowledgeBatch" } };
      }
      throw new Error(`unexpected ${request.kind}`);
    },
    async subscribe(_listener: (event: ServiceEvent) => void) {
      return () => undefined;
    },
  };
  return { client: new MirnoClient(transport), log, maxInFlight: () => maxInFlight };
}

const started: QueryEvent = {
  kind: "started",
  queryId: "q1",
  artifactId: "a1",
  version: 1,
  target,
  columns,
  resultId: "r1",
};
const batch = (sequence: number): QueryEvent => ({
  kind: "batch",
  queryId: "q1",
  sequence,
  pageId: `pg${sequence}`,
  rows: 2,
});
const finished = (rows: number): QueryEvent => ({
  kind: "finished",
  queryId: "q1",
  summary: {
    resultId: "r1",
    target,
    columns,
    rows,
    pages: Math.ceil(rows / 2),
    elapsedMs: 5,
    truncated: null,
    executedAt: "2026-12-22T10:00:00Z",
  },
});

/** The run is taken before its events, because it is let go of once it has ended. */
const settle = (run: ResultSet) => until(() => run.status !== "running");

describe("query events", () => {
  it("fetches each page and then acknowledges it, one batch at a time", async () => {
    const { client, log, maxInFlight } = scripted();
    const runs = new QueryRuns(
      client,
      () => undefined,
      () => true,
    );
    const run = runs.obtain("q1");
    for (const event of [started, batch(0), batch(1), batch(2), finished(6)]) runs.handle(event);
    await settle(run);
    expect(log).toEqual(["getPage:0", "ack:0", "getPage:1", "ack:1", "getPage:2", "ack:2"]);
    expect(maxInFlight()).toBe(1);
    expect(run.status).toBe("ready");
    expect(run.rows.rowCount).toBe(6);
    expect(run.summary?.rows).toBe(6);
  });

  it("holds events that arrive before started and applies them in order", async () => {
    const { client, log } = scripted();
    const runs = new QueryRuns(
      client,
      () => undefined,
      () => true,
    );
    const run = runs.obtain("q1");
    runs.handle(batch(0));
    runs.handle(finished(2));
    expect(run.status).toBe("running");
    runs.handle(started);
    await settle(run);
    expect(log).toEqual(["getPage:0", "ack:0"]);
    expect(run.status).toBe("ready");
  });

  it("does not report finished until every page has arrived", async () => {
    const { client } = scripted();
    const seen: string[] = [];
    const runs = new QueryRuns(
      client,
      (run, _id, _b, kind) => seen.push(`${kind}:${run.rows.loadedCount}`),
      () => true,
    );
    const run = runs.obtain("q1");
    for (const event of [started, batch(0), batch(1), finished(4)]) runs.handle(event);
    await settle(run);
    expect(seen).toEqual(["started:0", "finished:4"]);
  });

  it("marks the result expired, not failed, when a page has expired", async () => {
    const { client, log } = scripted({ failPage: { sequence: 1, code: "RESULT_EXPIRED" } });
    const kinds: string[] = [];
    const runs = new QueryRuns(
      client,
      (_r, _id, _b, kind) => kinds.push(kind),
      () => true,
    );
    const run = runs.obtain("q1");
    for (const event of [started, batch(0), batch(1), batch(2), finished(6)]) runs.handle(event);
    await settle(run);
    expect(run.status).toBe("expired");
    expect(run.error?.code).toBe("RESULT_EXPIRED");
    expect(kinds).toContain("expired");
    expect(kinds).not.toContain("failed");
    expect(log).not.toContain("getPage:2");
  });

  it("fails on an unexpected page error", async () => {
    const { client } = scripted({ failPage: { sequence: 0, code: "INTERNAL" } });
    const runs = new QueryRuns(
      client,
      () => undefined,
      () => true,
    );
    const run = runs.obtain("q1");
    for (const event of [started, batch(0), finished(2)]) runs.handle(event);
    await settle(run);
    expect(run.status).toBe("failed");
  });

  it("tolerates an acknowledgement that arrives after the result expired", async () => {
    const { client } = scripted({ failAck: true });
    const runs = new QueryRuns(
      client,
      () => undefined,
      () => true,
    );
    const run = runs.obtain("q1");
    for (const event of [started, batch(0), finished(2)]) runs.handle(event);
    await settle(run);
    expect(run.status).toBe("ready");
    expect(run.rows.rowCount).toBe(2);
  });

  it("records an unconfirmed cancel", async () => {
    const { client } = scripted();
    const runs = new QueryRuns(
      client,
      () => undefined,
      () => true,
    );
    const run = runs.obtain("q1");
    for (const event of [
      started,
      batch(0),
      { kind: "cancelled", queryId: "q1", confirmed: false } satisfies QueryEvent,
    ])
      runs.handle(event);
    await settle(run);
    expect(run.status).toBe("cancelled");
    expect(run.cancelConfirmed).toBe(false);
    expect(run.rows.loadedCount).toBe(2);
  });

  it("handles a query that fails before it starts", async () => {
    const { client } = scripted();
    const runs = new QueryRuns(
      client,
      () => undefined,
      () => true,
    );
    const run = runs.obtain("q1");
    runs.handle({
      kind: "failed",
      queryId: "q1",
      error: { code: "SQL_NOT_UNDERSTOOD", message: "near FORM" },
    } as QueryEvent);
    await settle(run);
    expect(run.status).toBe("failed");
    expect(run.error?.message).toBe("near FORM");
  });

  it("acknowledges rows that no tab shows without fetching them, and keeps none", async () => {
    const { client, log } = scripted();
    let shown = true;
    const skipped: boolean[] = [];
    const runs = new QueryRuns(
      client,
      (_run, _id, _binding, kind, wasSkipped) => {
        if (kind === "finished") skipped.push(wasSkipped);
      },
      () => shown,
    );
    const run = runs.obtain("q1");
    runs.handle(started);
    runs.handle(batch(0));
    await until(() => log.includes("ack:0"));
    shown = false;
    for (const event of [batch(1), batch(2), finished(6)]) runs.handle(event);
    await settle(run);
    expect(log).toEqual(["getPage:0", "ack:0", "ack:1", "ack:2"]);
    expect(skipped).toEqual([true]);
    expect(run.rows.loadedCount).toBe(0);
  });

  it("lets go of a run once it has ended", async () => {
    const { client, log } = scripted();
    const runs = new QueryRuns(
      client,
      () => undefined,
      () => true,
    );
    const run = runs.obtain("q1");
    for (const event of [started, batch(0)]) runs.handle(event);
    await until(() => log.includes("ack:0"));
    expect(runs.obtain("q1")).toBe(run);
    runs.handle(finished(2));
    await settle(run);
    expect(runs.obtain("q1")).not.toBe(run);
  });

  it("MirnoError carries the service error", () => {
    expect(new MirnoError({ code: "INTERNAL", message: "x" }).detail.code).toBe("INTERNAL");
  });
});

describe("query events that are repeated, late or missing", () => {
  const follow = (client: MirnoClient, kinds: string[] = []) =>
    new QueryRuns(
      client,
      (_run, _id, _binding, kind) => kinds.push(kind),
      () => true,
    );

  it("ignores a second started", async () => {
    const { client } = scripted();
    const kinds: string[] = [];
    const runs = follow(client, kinds);
    const run = runs.obtain("q1");
    runs.handle(started);
    runs.handle({ ...started, columns: [], resultId: "r2" });
    runs.handle(finished(0));
    await settle(run);
    expect(kinds).toEqual(["started", "finished"]);
    expect(run.resultId).toBe("r1");
    expect(run.columns).toEqual(columns);
  });

  it("reports a repeated terminal event once", async () => {
    const { client } = scripted();
    const kinds: string[] = [];
    const runs = follow(client, kinds);
    const run = runs.obtain("q1");
    for (const event of [started, batch(0), finished(2), finished(2)]) runs.handle(event);
    await settle(run);
    expect(kinds).toEqual(["started", "finished"]);
  });

  it("leaves a finished run alone when a batch arrives for it afterwards", async () => {
    const { client, log } = scripted();
    const runs = follow(client);
    const run = runs.obtain("q1");
    for (const event of [started, batch(0), finished(2)]) runs.handle(event);
    await settle(run);
    runs.handle(batch(1));
    await quiet();
    expect(log).toEqual(["getPage:0", "ack:0"]);
    expect(run.status).toBe("ready");
    expect(run.rows.loadedCount).toBe(2);
  });

  it("takes batches in the order they arrive even when a sequence number is missing", async () => {
    const { client, log } = scripted();
    const runs = follow(client);
    const run = runs.obtain("q1");
    for (const event of [started, batch(0), batch(2), finished(4)]) runs.handle(event);
    await settle(run);
    expect(log).toEqual(["getPage:0", "ack:0", "getPage:2", "ack:2"]);
    expect(run.status).toBe("ready");
  });

  it("confirms a stop that the service confirmed and keeps the rows that came", async () => {
    const { client } = scripted();
    const runs = follow(client);
    const run = runs.obtain("q1");
    for (const event of [
      started,
      batch(0),
      { kind: "cancelled", queryId: "q1", confirmed: true } satisfies QueryEvent,
    ])
      runs.handle(event);
    await settle(run);
    expect(run.status).toBe("cancelled");
    expect(run.cancelConfirmed).toBe(true);
    expect(run.rows.loadedCount).toBe(2);
  });

  it("ends a run whose link was lost, and ignores what comes for it afterwards", async () => {
    const { client } = scripted();
    const kinds: string[] = [];
    const runs = follow(client, kinds);
    const run = runs.obtain("q1");
    runs.handle(started);
    runs.lose("q1", { code: "DISCONNECTED", message: "The link was lost." });
    for (const event of [batch(0), finished(2)]) runs.handle(event);
    await quiet();
    expect(run.status).toBe("failed");
    expect(run.error?.code).toBe("DISCONNECTED");
    expect(kinds).toEqual(["started"]);
  });

  it("does not start a run that was lost before it started", async () => {
    const { client } = scripted();
    const kinds: string[] = [];
    const runs = follow(client, kinds);
    const run = runs.obtain("q1");
    runs.lose("q1", { code: "DISCONNECTED", message: "The link was lost." });
    runs.handle(started);
    await quiet();
    expect(run.status).toBe("failed");
    expect(kinds).toEqual([]);
  });

  it("holds a run that was lost before it started until it has a place", () => {
    const { client } = scripted();
    const runs = follow(client);
    const run = runs.obtain("q1");
    runs.lose("q1", { code: "DISCONNECTED", message: "The link was lost." });
    expect(runs.obtain("q1")).toBe(run);
    runs.bind("q1", { artifactId: "a1", version: 1 });
    expect(runs.obtain("q1")).not.toBe(run);
  });
});
