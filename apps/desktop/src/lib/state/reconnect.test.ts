import { describe, expect, it } from "vitest";
import { gate, open } from "../testing/harness";
import { until } from "../testing/wait";

describe("after the link to the service came back", () => {
  it("loads the open conversations again and ends a turn that is over", async () => {
    const { app, transport } = await open("investigation");
    const thread = app.threads.list.items[0]!;
    await app.threads.conversations.open(thread.id);
    const conversation = app.threads.conversations.conversations.get(thread.id)!;
    const stored = transport.service.messages.get(thread.id)!;
    const missed = { ...stored[0]!, id: "msg_missed", role: "agent" as const };
    conversation.apply({
      kind: "turnStarted",
      turnId: "turn_missed",
      threadId: thread.id,
      messageId: missed.id,
      providerId: "codex",
      question: stored[0]!,
    });
    expect(conversation.running).toBe(true);
    transport.service.messages.set(thread.id, [
      ...stored,
      { ...missed, parts: [{ kind: "text", text: "Said while away." }] },
    ]);
    await app.refetchAfterReconnect();
    expect(conversation.running).toBe(false);
    expect(conversation.messages.at(-1)).toMatchObject({
      id: missed.id,
      streaming: false,
      parts: [{ kind: "text", text: "Said while away." }],
    });
  });

  it("fetches once when the link is up again, which it reaches through connecting", async () => {
    const { app, transport } = await open("fresh");
    const boots = gate(transport, "bootstrap");
    app.linkChanged("connected");
    expect(boots.seen).toHaveLength(0);
    for (const state of ["disconnected", "connecting", "disconnected", "connecting"] as const)
      app.linkChanged(state);
    expect(boots.seen).toHaveLength(0);
    app.linkChanged("connected");
    await until(() => boots.seen.length === 1);
    app.linkChanged("connecting");
    app.linkChanged("connected");
    expect(boots.seen).toHaveLength(1);
  });

  it("stops a query whose events were missed, and says what happened", async () => {
    const { app, transport } = await open("fresh", { streamDelayMs: 10_000 });
    const stops = gate(transport, "cancelQuery");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    await app.runner.run(tab, "statement");
    const queryId = tab.runningQueryId;
    expect(queryId).not.toBeNull();
    await app.refetchAfterReconnect();
    expect(tab.busy).toBe(false);
    expect(tab.activeResult).toMatchObject({
      status: "failed",
      error: { code: "DISCONNECTED", nextAction: "runAgain" },
    });
    expect(stops.seen).toEqual([{ kind: "cancelQuery", queryId }]);
    // Nothing follows the run any more: asking for it starts an empty one.
    expect(app.runner.runs.obtain(queryId!)).not.toBe(tab.activeResult);
  });

  it("shows the result of a query that finished while the link was down", async () => {
    const { app, transport } = await open("fresh");
    const stops = gate(transport, "cancelQuery");
    const { emit } = transport.service;
    // The link is down for events only, so the run itself reaches the service.
    transport.service.emit = (event) => {
      if (event.kind !== "query" || event.event.kind === "started")
        emit.call(transport.service, event);
    };
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    await app.runner.run(tab, "statement");
    expect(tab.busy).toBe(true);
    const stored = () => transport.service.artifacts.get(tab.artifactId)?.versions.at(-1)?.result;
    await until(() => stored() != null);
    await app.refetchAfterReconnect();
    expect(tab.busy).toBe(false);
    await until(() => tab.activeResult?.status === "ready");
    expect(stops.seen).toHaveLength(0);
  });

  it("does not fetch a thread that was never opened", async () => {
    const { app, transport } = await open("investigation");
    const requests: string[] = [];
    const send = transport.send.bind(transport);
    transport.send = (request) => {
      requests.push(request.kind);
      return send(request);
    };
    await app.refetchAfterReconnect();
    expect(requests).not.toContain("getThread");
  });
});
