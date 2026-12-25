// One conversation that goes from one agent to the other, against the real service. Scripts stand in
// for both.

import assert from "node:assert/strict";
import { after, before, it } from "node:test";
import { defaults } from "../../scripts/lib/project.mjs";
import { buildTools } from "../../scripts/lib/tools.mjs";
import { App, script } from "./harness.mjs";
import { OPEN, newThread, read } from "./scenarios.mjs";

const { claudeCode, codex } = defaults.agents;
let app;
before(async () => {
  app = await App.start(buildTools().bridge, async (bin) => {
    await script("fake-claude.mjs", claudeCode.program)(bin);
    await script("fake-codex.mjs", codex.program)(bin);
  });
});
after(() => app?.stop());

/** The question tells the stand-in what to answer. Escaped, only the answer itself has the word. */
const ANSWER = "SENTINEL-ANSWER";
const questionOf = (steps) => JSON.stringify(steps).replaceAll(ANSWER, "SENTINEL-\\u0041NSWER");

async function ask(threadId, agent, steps, summary = null) {
  await app.request({
    kind: "sendPrompt",
    threadId,
    connectionId: OPEN,
    providerId: agent.id,
    model: null,
    effort: null,
    text: questionOf(steps),
    summary,
    attachments: [],
  });
  const event = await app.nextAgent("accessRequested", "turnFinished");
  if (event.kind === "accessRequested") {
    const accessRequestId = event.request.id;
    await app.request({ kind: "resolveAccess", accessRequestId, allow: true, deniedColumns: [] });
    await app.nextAgent("turnFinished");
  }
  return app.notes("questions.ndjson").at(-1);
}

const draft = async (threadId, agent) =>
  (await app.request({ kind: "draftSummary", threadId, providerId: agent.id })).draft;

for (const [first, second] of [
  [claudeCode, codex],
  [codex, claudeCode],
]) {
  it(`${second.name} hears of ${first.name}'s part only what the person sent`, async () => {
    await app.provider(first.id);
    await app.request({ kind: "connect", connectionId: OPEN });
    const thread = await newThread(app);
    await ask(thread, first, [read(OPEN), { say: ANSWER }]);
    const { thread: stored } = await app.request({ kind: "getThread", threadId: thread });
    assert.ok(JSON.stringify(stored.messages.at(-1)).includes(ANSWER), "it was answered");
    assert.equal(await draft(thread, first), null);

    const { answeredBy, text } = await draft(thread, second);
    assert.deepEqual(answeredBy, [first.name]);
    assert.match(text, /select count/);
    assert.ok(!text.includes(ANSWER), text);

    const alone = await ask(thread, second, [{ say: "Yes." }]);
    assert.doesNotMatch(alone, /SENTINEL-ANSWER|select count|"summary"/);

    await ask(thread, first, [{ say: ANSWER }]);
    const told = await ask(thread, second, [{ say: "Yes." }], 'We "counted" people.');
    assert.ok(told.includes(JSON.stringify({ summary: 'We "counted" people.' })), told);
    assert.doesNotMatch(told, /SENTINEL-ANSWER/);
    assert.equal(await draft(thread, second), null);
  });
}
