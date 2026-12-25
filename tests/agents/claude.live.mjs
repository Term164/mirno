// The real Claude Code against the real service. Run with: pnpm test:agents:live
//
// This uses the Claude Code installed here with your own sign-in, and it counts towards your
// usage. It only reads synthetic sample data. It is never part of the normal checks.

import assert from "node:assert/strict";
import { after, before, it } from "node:test";
import { defaults } from "../../scripts/lib/project.mjs";
import { buildTools } from "../../scripts/lib/tools.mjs";
import { App, real } from "./harness.mjs";

const CONNECTION = "con_lumen_production";
const MODEL = "haiku";
let app;
before(async () => {
  app = await App.start(buildTools().bridge, real(defaults.agents.claudeCode.program));
});
after(() => app?.stop());

/** Asks, answers every request for access with `allow`, and returns the finished turn. */
async function ask(threadId, text, allow) {
  await app.request({
    kind: "sendPrompt",
    threadId,
    connectionId: CONNECTION,
    providerId: defaults.agents.claudeCode.id,
    model: MODEL,
    effort: null,
    text,
    summary: null,
    attachments: [],
  });
  let requests = 0;
  for (;;) {
    const event = await app.nextAgent("turnFinished", "accessRequested");
    if (event.kind === "turnFinished") {
      const { thread } = await app.request({ kind: "getThread", threadId });
      const { parts } = thread.messages.at(-1);
      const answer = parts.flatMap((part) => (part.kind === "text" ? [part.text] : [])).join("");
      const tabs = parts.filter((part) => part.kind === "artifact").length;
      console.log(`\n> ${text}\n${answer}\n(${tabs} tabs, asked for access ${requests} times)`);
      return { event, answer, tabs, requests };
    }
    requests += 1;
    await app.request({
      kind: "resolveAccess",
      accessRequestId: event.request.id,
      allow,
      deniedColumns: [],
    });
  }
}

it("reads what it was allowed to, follows up, and stops reading once that is taken back", async (t) => {
  const claude = await app.provider(defaults.agents.claudeCode.id);
  if (claude.status.kind !== "ready") return t.skip(`Claude Code is ${claude.status.kind}`);
  await app.request({ kind: "connect", connectionId: CONNECTION });
  const { thread } = await app.request({
    kind: "createThread",
    projectId: "prj_lumen",
    title: null,
  });

  const first = await ask(thread.id, "How many accounts are there in each country?", true);
  assert.equal(first.event.outcome, "completed", JSON.stringify(first.event.error));
  assert.ok(first.tabs > 0, "a query was run");
  assert.ok(first.requests > 0, "a person was asked");

  const second = await ask(thread.id, "Which of those has the most?", true);
  assert.equal(second.event.outcome, "completed", JSON.stringify(second.event.error));

  const { grants } = await app.request({ kind: "listGrants", projectId: "prj_lumen" });
  for (const grant of grants) await app.request({ kind: "revokeGrant", grantId: grant.id });
  const third = await ask(thread.id, "Run that query again to check for new accounts.", false);
  assert.ok(third.requests > 0, "it had to ask again");
  assert.equal(third.tabs, 0, "nothing was read");
});
