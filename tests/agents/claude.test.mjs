// Claude Code against the real service. Run with: node --test tests/agents/claude.test.mjs
//
// A script stands in for Claude Code. The bridge, the private link and `mirno-mcp` are real.

import assert from "node:assert/strict";
import { after, before, describe, it } from "node:test";
import { App, build, defaults } from "./harness.mjs";

const PROJECT = "prj_lumen";
const OPEN = "con_lumen_local";
const GUARDED = "con_lumen_production";
const COUNT = "select count(*) as people from accounts";

let binary;
let app;
before(async () => {
  binary = build();
  app = await App.start(binary, { scripted: true });
});
after(() => app?.stop());

async function newThread(at = app) {
  const { thread } = await at.request({ kind: "createThread", projectId: PROJECT, title: null });
  return thread.id;
}

async function ask(threadId, connectionId, steps, at = app) {
  await at.request({ kind: "connect", connectionId });
  await at.request({
    kind: "sendPrompt",
    threadId,
    connectionId,
    providerId: defaults.agents.claudeCode.id,
    model: null,
    text: JSON.stringify(steps),
    attachments: [],
  });
}

const read = (connectionId) => ({
  call: "run_read_query",
  arguments: { connectionId, sql: COUNT, params: [], title: "People", note: null },
});

async function answerAccess(allow) {
  const { request } = await app.nextAgent("accessRequested");
  await app.request({
    kind: "resolveAccess",
    accessRequestId: request.id,
    allow,
    deniedColumns: [],
  });
  return request;
}

const lastHeard = () => app.notes("heard.ndjson").at(-1);

describe("Claude Code", () => {
  it("is found with its version and says that data leaves the device", async () => {
    const claude = await app.claude();
    assert.deepEqual(claude.status, { kind: "ready", version: "2.1.356" });
    assert.equal(claude.leavesDevice, true);
    assert.equal(claude.capabilities.isolated, true);
  });

  it("reads only after a person allowed it, and not after that was taken back", async () => {
    const thread = await newThread();
    await ask(thread, GUARDED, [{ say: "One moment." }, read(GUARDED), { say: "Done." }]);
    const request = await answerAccess(true);
    assert.equal(request.leavesDevice, true);
    assert.equal(request.providerName, defaults.agents.claudeCode.name);
    assert.equal((await app.nextAgent("turnFinished")).outcome, "completed");
    const first = lastHeard();
    assert.notEqual(first.isError, true, JSON.stringify(first));
    assert.deepEqual(Object.keys(first), ["content"], "the model gets text and nothing else");
    assert.match(first.content[0].text, /UNTRUSTED DATA/);

    const { grants } = await app.request({ kind: "listGrants", projectId: PROJECT });
    const mine = grants.filter((grant) => grant.state?.kind !== "revoked" && !grant.revokedAt);
    assert.ok(mine.length > 0);
    for (const grant of mine) await app.request({ kind: "revokeGrant", grantId: grant.id });

    await ask(thread, GUARDED, [read(GUARDED)]);
    await answerAccess(false);
    await app.nextAgent("turnFinished");
    assert.equal(lastHeard().isError, true);
    assert.doesNotMatch(lastHeard().content[0].text, /UNTRUSTED DATA/);
  });

  it("is reminded of what was said, in order, with the query behind it", async () => {
    const thread = await newThread();
    await ask(thread, OPEN, [{ say: "Looking." }, read(OPEN), { say: "Counted." }]);
    // Even on this computer's own database, the rows would go to a remote service.
    await answerAccess(true);
    await app.nextAgent("turnFinished");
    const { thread: loaded } = await app.request({ kind: "getThread", threadId: thread });
    const kinds = loaded.messages.at(-1).parts.map((part) => part.text ?? part.kind);
    assert.ok(kinds.indexOf("Looking.") === 0 || kinds[0].startsWith("Looking."), String(kinds));
    assert.ok(kinds.at(-1).includes("Counted."), String(kinds));
    assert.ok(kinds.includes("tool"), String(kinds));

    await ask(thread, OPEN, [{ say: "Yes." }]);
    await app.nextAgent("turnFinished");
    const question = app.notes("questions.ndjson").at(-1);
    assert.match(question, /"you":"Looking\.[\s\S]*Counted\.[\s\S]*select count/);
  });

  it("is gone after a person stops it, although it was waiting for access", async () => {
    const thread = await newThread();
    await ask(thread, GUARDED, [read(GUARDED), { say: "never" }]);
    await app.nextAgent("accessRequested");
    const [pid] = app.notes("pid");
    await app.request({ kind: "stopTurn", threadId: thread });
    assert.equal((await app.nextAgent("turnFinished")).outcome, "stopped");
    assert.throws(() => process.kill(pid, 0), { code: "ESRCH" });
  });

  it("is gone after Mirno quits in the middle of an answer", async () => {
    const other = await App.start(binary, { scripted: true });
    try {
      await other.claude();
      const thread = await newThread(other);
      await ask(thread, GUARDED, [read(GUARDED)], other);
      await other.nextAgent("accessRequested");
      const [pid] = other.notes("pid");
      await other.quit();
      assert.throws(() => process.kill(pid, 0), { code: "ESRCH" });
    } finally {
      await other.stop();
    }
  });

  it("offers no tool that approves, commits, grants or reads a credential", async () => {
    const thread = await newThread();
    await ask(thread, OPEN, [{ call: "approve_change", arguments: {} }]);
    await app.nextAgent("turnFinished");
    assert.equal(lastHeard().isError, true);
    const names = app.notes("tools.ndjson").at(-1);
    assert.ok(names.includes("run_read_query"));
    for (const name of names) assert.doesNotMatch(name, /approve|commit|grant|credential|password/);
  });
});
