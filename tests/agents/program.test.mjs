// A program that lies where Mirno does not look, picked by a person. The one that Mirno finds is a
// stub that cannot answer.

import assert from "node:assert/strict";
import { mkdirSync, rmSync } from "node:fs";
import { join } from "node:path";
import { it } from "node:test";
import { defaults } from "../../scripts/lib/project.mjs";
import { buildTools, fileOf } from "../../scripts/lib/tools.mjs";
import { App, script } from "./harness.mjs";
import { OPEN, newThread } from "./scenarios.mjs";

const agent = defaults.agents.claudeCode;
const OWN = "own";
const PICKED = join(OWN, "my-agent");

it("a picked program answers, also after a restart, and nothing takes its place", async (t) => {
  const binary = buildTools().bridge;
  const install = (bin) => {
    mkdirSync(join(bin, OWN));
    script("fake-claude.mjs", PICKED)(bin);
  };
  let app = await App.start(binary, install, fileOf(PICKED));
  t.after(() => app.stop());
  const path = join(app.bin, fileOf(PICKED));

  const found = await app.provider(agent.id);
  assert.equal(found.status.kind, "unavailable");
  assert.deepEqual(found.program, { path: join(app.bin, fileOf(agent.program)), chosen: false });

  const { provider } = await app.request({ kind: "chooseProgram", providerId: agent.id });
  assert.equal(provider.status.kind, "ready");
  assert.deepEqual(provider.program, { path, chosen: true });

  await app.quit();
  app = await app.reopen(binary);
  assert.equal((await app.provider(agent.id)).status.kind, "ready");
  await app.request({ kind: "connect", connectionId: OPEN });
  await app.request({
    kind: "sendPrompt",
    threadId: await newThread(app),
    connectionId: OPEN,
    providerId: agent.id,
    model: null,
    effort: null,
    text: JSON.stringify([{ say: "Hello" }]),
    summary: null,
    attachments: [],
  });
  assert.equal((await app.nextAgent("turnFinished")).outcome, "completed");
  assert.equal(app.notes(join(OWN, "questions.ndjson")).length, 1);

  rmSync(path);
  const gone = await app.provider(agent.id);
  assert.equal(gone.status.kind, "unavailable");
  assert.match(gone.status.reason, /The program you chose is not there any more/);

  const forgotten = await app.request({ kind: "forgetProgram", providerId: agent.id });
  assert.deepEqual(forgotten.provider.program, found.program);
});
