// One conversation that goes from one agent to the other, against the real service. Scripts stand in
// for both.

import assert from "node:assert/strict";
import { after, before, it } from "node:test";
import { App, build, defaults, script } from "./harness.mjs";
import { OPEN, newThread, read } from "./scenarios.mjs";

const { claudeCode, codex } = defaults.agents;
let app;
before(async () => {
  app = await App.start(build(), async (bin) => {
    await script("fake-claude.mjs", claudeCode.program)(bin);
    await script("fake-codex.mjs", codex.program)(bin);
  });
});
after(() => app?.stop());

async function ask(threadId, agent, steps, summary = null) {
  await app.request({
    kind: "sendPrompt",
    threadId,
    connectionId: OPEN,
    providerId: agent.id,
    model: null,
    text: JSON.stringify(steps),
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
    await ask(thread, first, [read(OPEN), { say: "SENTINEL-ANSWER" }]);
    assert.equal(await draft(thread, first), null);

    const { answeredBy, text } = await draft(thread, second);
    assert.deepEqual(answeredBy, [first.name]);
    assert.match(text, /select count/);
    assert.doesNotMatch(text.split("\nQuery ").at(-1), /SENTINEL-ANSWER/);

    const alone = await ask(thread, second, [{ say: "Yes." }]);
    assert.doesNotMatch(alone, /SENTINEL-ANSWER|select count|"summary"/);

    await ask(thread, first, [{ say: "SENTINEL-ANSWER" }]);
    const told = await ask(thread, second, [{ say: "Yes." }], 'We "counted" people.');
    assert.ok(told.includes(JSON.stringify({ summary: 'We "counted" people.' })), told);
    assert.doesNotMatch(told, /SENTINEL-ANSWER/);
    assert.equal(await draft(thread, second), null);
  });
}
