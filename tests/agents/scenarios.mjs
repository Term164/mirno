// Whole answers against the real service, the same for every agent.
//
// The last line of a question is a JSON list of steps, and whatever stands in for the agent or for
// its model does them in order:
//
//   { "say": "text" }                          speaks
//   { "call": "tool_name", "arguments": {} }   calls a tool of Mirno
//
// It writes beside itself what it was asked (`questions.ndjson`), which tools it had
// (`tools.ndjson`), what each call gave it (`heard.ndjson`: `{ text, refused }`), which model
// and level it was given (`chosen.ndjson`: `{ model, effort }`) and its number (`pid`).

import assert from "node:assert/strict";
import { after, before, describe, it } from "node:test";
import { defaults } from "../../scripts/lib/project.mjs";
import { buildTools } from "../../scripts/lib/tools.mjs";
import { App, agents } from "./harness.mjs";

const PROJECT = "prj_lumen";
export const OPEN = "con_lumen_local";
const GUARDED = "con_lumen_production";
const COUNT = "select count(*) as people from accounts";
/** Windows ends what a program started a moment after the program itself. */
const LEAVES_WITHIN_MS = process.platform === "win32" ? 3000 : 0;

function isRunning(pid) {
  try {
    process.kill(pid, 0);
    return true;
  } catch (error) {
    assert.equal(error.code, "ESRCH");
    return false;
  }
}

async function isGone(pid) {
  const latest = Date.now() + LEAVES_WITHIN_MS;
  while (isRunning(pid) && Date.now() < latest) await new Promise((done) => setTimeout(done, 20));
  assert.ok(!isRunning(pid), "the agent is still running");
}

export async function newThread(at) {
  const { thread } = await at.request({ kind: "createThread", projectId: PROJECT, title: null });
  return thread.id;
}

export const read = (connectionId) => ({
  call: "run_read_query",
  arguments: { connectionId, sql: COUNT, params: [], title: "People", note: null },
});

/**
 * What every agent has to get right. `agent` is its entry in the settings, `version` the one it
 * tells, `install` puts it where the service looks first, and `finally` looks at what is left of
 * all the answers.
 */
export function describeAgent(agent, { version, install, finally: check }) {
  describe(agent.name, () => {
    let binary;
    let app;
    before(async () => {
      binary = buildTools().bridge;
      app = await App.start(binary, install);
    });
    after(() => app?.stop());

    async function ask(threadId, connectionId, steps, at = app, choice = {}) {
      await at.request({ kind: "connect", connectionId });
      await at.request({
        kind: "sendPrompt",
        threadId,
        connectionId,
        providerId: agent.id,
        model: null,
        effort: null,
        ...choice,
        text: JSON.stringify(steps),
        summary: null,
        attachments: [],
      });
    }

    async function answerAccess(allow) {
      const event = await app.nextAgent("accessRequested", "turnFinished");
      assert.equal(event.kind, "accessRequested", JSON.stringify(event));
      const { request } = event;
      await app.request({
        kind: "resolveAccess",
        accessRequestId: request.id,
        allow,
        deniedColumns: [],
      });
      return request;
    }

    const lastHeard = () => app.notes("heard.ndjson").at(-1);

    it("is found with its version and says that data leaves the device", async () => {
      const found = await app.provider(agent.id);
      assert.deepEqual(found.status, { kind: "ready", version });
      assert.ok(found.models.length > 0);
      assert.equal(found.leavesDevice, true);
      assert.equal(found.capabilities.isolated, true);
      // A test must not start another agent of the person, not even to look at it.
      for (const { id } of agents) {
        const { status } = await app.provider(id);
        assert.equal(status.kind === "ready", id === agent.id, id);
      }
    });

    it("answers with the model and the level a person chose, and refuses one it does not list", async () => {
      const { models } = await app.provider(agent.id);
      const model = models.find(({ efforts }) => efforts.length > 0);
      assert.ok(model, "a model with levels is listed");
      const thread = await newThread(app);
      const choice = { model: model.id, effort: model.efforts[0] };
      await ask(thread, OPEN, [{ say: "Yes." }], app, choice);
      assert.equal((await app.nextAgent("turnFinished")).outcome, "completed");
      assert.deepEqual(app.notes("chosen.ndjson").at(-1), choice);
      await ask(thread, OPEN, [{ say: "Yes." }], app, { ...choice, effort: "gone" });
      const refused = await app.nextAgent("turnFinished");
      assert.equal(refused.outcome, "failed");
      assert.match(refused.error.message, /thinking level/);
    });

    it("reads only after a person allowed it, and not after that was taken back", async () => {
      const thread = await newThread(app);
      await ask(thread, GUARDED, [{ say: "One moment." }, read(GUARDED), { say: "Done." }]);
      const request = await answerAccess(true);
      assert.equal(request.leavesDevice, true);
      assert.equal(request.providerName, agent.name);
      assert.equal((await app.nextAgent("turnFinished")).outcome, "completed");
      const first = lastHeard();
      assert.equal(first.refused, false, JSON.stringify(first));
      assert.match(first.text, /UNTRUSTED DATA/);

      const { grants } = await app.request({ kind: "listGrants", projectId: PROJECT });
      const mine = grants.filter((grant) => grant.state?.kind !== "revoked" && !grant.revokedAt);
      assert.ok(mine.length > 0);
      for (const grant of mine) await app.request({ kind: "revokeGrant", grantId: grant.id });

      await ask(thread, GUARDED, [read(GUARDED)]);
      await answerAccess(false);
      await app.nextAgent("turnFinished");
      assert.equal(lastHeard().refused, true);
      assert.doesNotMatch(lastHeard().text, /UNTRUSTED DATA/);
    });

    it("is reminded of what was said, in order, with the query behind it", async () => {
      const thread = await newThread(app);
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
      const thread = await newThread(app);
      await ask(thread, GUARDED, [read(GUARDED), { say: "never" }]);
      await app.nextAgent("accessRequested");
      const [pid] = app.notes("pid");
      await app.request({ kind: "stopTurn", threadId: thread });
      assert.equal((await app.nextAgent("turnFinished")).outcome, "stopped");
      assert.throws(() => process.kill(pid, 0), { code: "ESRCH" });
    });

    it("is gone after Mirno quits in the middle of an answer", async () => {
      const other = await App.start(binary, install);
      try {
        await other.provider(agent.id);
        const thread = await newThread(other);
        await ask(thread, GUARDED, [read(GUARDED)], other);
        await other.nextAgent("accessRequested");
        const [pid] = other.notes("pid");
        await other.quit();
        await isGone(pid);
      } finally {
        await other.stop();
      }
    });

    it("offers no tool that approves, commits, grants or reads a credential", async () => {
      const thread = await newThread(app);
      await ask(thread, OPEN, [{ call: "approve_change", arguments: {} }]);
      await app.nextAgent("turnFinished");
      assert.equal(lastHeard().refused, true);
      const names = app.notes("tools.ndjson").at(-1);
      assert.ok(names.includes("run_read_query"));
      for (const name of names)
        assert.doesNotMatch(name, /approve|commit|grant|credential|password/);
    });

    if (check) it("kept to Mirno's tools and saved nothing", () => check(app));
  });
}
