import type { Proposal, Receipt, Request, ServiceEvent } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { settle } from "./wait";
import { analyze, createMemoryTransport } from "./memory-transport";
import { fixture } from "./fixtures";
import {
  fallbackScenario,
  fillText,
  attachedChartScenario,
  scenarioFor,
  scenarios,
  signupsScenario,
} from "./memory/scenario";

describe("scenarios", () => {
  it("pick the scenario whose trigger matches, else the fallback", () => {
    expect(scenarioFor("Which country gained the most signups?", false)).toBe(signupsScenario);
    expect(scenarioFor("Tell me a joke", false)).toBe(fallbackScenario);
    // A chart of a tab needs the tab.
    expect(scenarioFor("Show signups as a chart", true)).toBe(attachedChartScenario);
    expect(scenarioFor("Show signups as a chart", false)).toBe(signupsScenario);
    expect(scenarios.every((s) => s.steps.length > 0)).toBe(true);
  });

  it("fill placeholders and leave unknown ones empty", () => {
    expect(fillText("{a} and {b}.", { a: "one" })).toBe("one and .");
  });

  it("can be replaced per transport", async () => {
    const custom = {
      id: "custom",
      trigger: /hello/,
      steps: [{ kind: "say" as const, text: "Hi." }],
    };
    const transport = createMemoryTransport(fixture("fresh").seed, { agentDelayMs: 0 }, [custom]);
    expect(scenarioFor("hello", false, [custom])).toBe(custom);
    expect(transport.service.log).toHaveLength(0);
  });
});

describe("the in-memory service", () => {
  it("answers a request kind it does not know with an error, not an exception", async () => {
    const transport = createMemoryTransport(fixture("fresh").seed);
    const unknown = { kind: "fromANewerService" } as unknown as Request;
    const outcome = await transport.send(unknown);
    expect(outcome.kind).toBe("error");
    const inherited = await transport.send({ kind: "toString" } as unknown as Request);
    expect(inherited.kind).toBe("error");
  });

  it("splits statements and counts parameters", () => {
    const spans = analyze("SELECT ?, ?; DELETE FROM t");
    expect(spans.map((s) => s.classification.kind)).toEqual(["read", "write"]);
    expect(spans[0]?.classification).toEqual({ kind: "read", parameters: 2 });
    // A span ends before its semicolon, like the service's.
    expect(spans.map((s) => [s.start, s.end])).toEqual([
      [0, 11],
      [13, 26],
    ]);
  });

  it("lists proposals, receipts and saved queries of the asked project only", async () => {
    const seed = fixture("fresh").seed;
    const own = seed.projects[0]!.id;
    const target = (projectId: string) => ({
      ...seed.saved![0]!.target,
      projectId,
    });
    seed.saved = [
      { ...seed.saved![0]!, id: "sav_own", target: target(own) },
      { ...seed.saved![0]!, id: "sav_other", target: target("prj_other") },
    ];
    seed.proposals = [
      { id: "prp_own", target: target(own) },
      { id: "prp_other", target: target("prj_other") },
    ] as unknown as Proposal[];
    seed.receipts = [
      { id: "rec_own", target: target(own) },
      { id: "rec_other", target: target("prj_other") },
    ] as unknown as Receipt[];
    const transport = createMemoryTransport(seed);
    const ask = async (request: Request) => {
      const outcome = await transport.send(request);
      if (outcome.kind !== "ok") throw new Error("the request failed");
      return outcome.response;
    };
    const saved = await ask({ kind: "listSavedQueries", projectId: own });
    const proposals = await ask({ kind: "listProposals", projectId: own });
    const receipts = await ask({ kind: "listReceipts", projectId: own });
    expect(saved.kind === "listSavedQueries" && saved.savedQueries.map((q) => q.id)).toEqual([
      "sav_own",
    ]);
    expect(proposals.kind === "listProposals" && proposals.proposals.map((p) => p.id)).toEqual([
      "prp_own",
    ]);
    expect(receipts.kind === "listReceipts" && receipts.receipts.map((r) => r.id)).toEqual([
      "rec_own",
    ]);
  });

  async function started() {
    const transport = createMemoryTransport(fixture("fresh").seed, { agentDelayMs: 0 });
    const events: ServiceEvent[] = [];
    await transport.subscribe((event) => events.push(event));
    const created = await transport.send({
      kind: "createArtifact",
      connectionId: "con_lumen_local",
      threadId: null,
      title: "t",
      sql: "SELECT 1",
      params: [],
    });
    if (created.kind !== "ok" || created.response.kind !== "createArtifact")
      throw new Error("the artifact was not made");
    return { transport, events, artifactId: created.response.artifact.id };
  }

  it("accepts a run on a disconnected connection and fails it with an event", async () => {
    const { transport, events, artifactId } = await started();
    await transport.send({ kind: "disconnect", connectionId: "con_lumen_local" });
    const outcome = await transport.send({
      kind: "runArtifact",
      artifactId,
      sql: "SELECT 1",
      params: [],
    });
    expect(outcome.kind).toBe("ok");
    await settle();
    const failed = events.find((e) => e.kind === "query" && e.event.kind === "failed");
    expect(failed).toMatchObject({ event: { error: { code: "DISCONNECTED" } } });
  });

  it("accepts a run on a table that does not exist and fails it with an event", async () => {
    const { transport, events, artifactId } = await started();
    const outcome = await transport.send({
      kind: "runArtifact",
      artifactId,
      sql: "SELECT * FROM nothing_here",
      params: [],
    });
    expect(outcome.kind).toBe("ok");
    await settle();
    const failed = events.find((e) => e.kind === "query" && e.event.kind === "failed");
    expect(failed).toMatchObject({ event: { error: { code: "DATABASE_ERROR" } } });
  });

  it("refuses requests about things that do not exist", async () => {
    const transport = createMemoryTransport(fixture("fresh").seed);
    const refused = await Promise.all([
      transport.send({ kind: "createThread", projectId: "nope", title: null }),
      transport.send({ kind: "deleteThread", threadId: "nope" }),
      transport.send({ kind: "deleteSavedQuery", savedQueryId: "nope" }),
      transport.send({ kind: "openReview", proposalId: "nope" }),
      transport.send({
        kind: "setDefaultConnection",
        projectId: "prj_lumen",
        connectionId: "nope",
      }),
    ]);
    expect(refused.map((o) => (o.kind === "error" ? o.error.code : o.kind))).toEqual(
      Array(5).fill("NOT_FOUND"),
    );
  });
});
