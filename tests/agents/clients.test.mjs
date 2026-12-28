// A paired program against the real service. Run with: node --test tests/agents/clients.test.mjs
//
// The bridge, the private link, the key file and `mirno-mcp` are real. Only the MCP host that
// starts `mirno-mcp` is a small stand-in.

import assert from "node:assert/strict";
import { existsSync, readFileSync, statSync } from "node:fs";
import { after, before, it } from "node:test";
import { McpProcess, PAGE_META_KEY, TICKET_META_KEY } from "../mcp/harness.mjs";
import { buildTools } from "../../scripts/lib/tools.mjs";
import { App } from "./harness.mjs";

const PROJECT = "prj_lumen";
const GUARDED = "con_lumen_production";
const COUNT = "select count(*) as people from accounts";

let binary;
let app;
const hosts = [];

before(async () => {
  binary = buildTools().bridge;
  app = await App.start(binary);
});
after(async () => {
  await Promise.all(hosts.map((host) => host.close()));
  await app?.stop();
});

async function pair(name) {
  const { client } = await app.request({ kind: "pairClient", projectId: PROJECT, name });
  return client;
}

/** Starts what Mirno says a host has to start. */
async function open({ program, arguments: args }) {
  const host = new McpProcess(program, args);
  hosts.push(host);
  await host.initialize();
  return host;
}

async function call(host, name, args = {}) {
  const { result, error } = await host.request("tools/call", { name, arguments: args });
  assert.equal(error, undefined, JSON.stringify(error));
  return {
    text: result.content[0].text,
    failed: result.isError === true,
    code: result.structuredContent?.error?.code,
    meta: result._meta,
  };
}

const read = (host, sql = COUNT) =>
  call(host, "run_read_query", { connectionId: GUARDED, sql, title: "People" });

async function answer(allow) {
  const { request } = await app.nextAgent("accessRequested");
  const { grant } = await app.request({
    kind: "resolveAccess",
    accessRequestId: request.id,
    allow,
    deniedColumns: [],
  });
  return { request, grant };
}

it("reads after a yes, until that is taken back or the program is removed", async () => {
  const client = await pair("Editor");
  const ticket = client.start.arguments.at(-1);
  // Who can open it on Windows is tested where the link is.
  if (process.platform !== "win32") assert.equal(statSync(ticket).mode & 0o777, 0o600);
  const { key } = JSON.parse(readFileSync(ticket, "utf8"));
  assert.ok(!JSON.stringify(client).includes(key));

  const host = await open(client.start);
  const targets = await call(host, "list_targets");
  assert.match(targets.text, /con_lumen_production/);
  assert.doesNotMatch(targets.text, /harbor/i);

  const first = read(host);
  const { request, grant } = await answer(true);
  assert.equal(request.actor.name, "Editor");
  assert.match((await first).text, /Rows returned: 1/);
  const again = await read(host);
  assert.equal(again.failed, false);
  const resultId = /Result id: (\S+)\./.exec(again.text)[1];

  const { meta, text } = await call(host, "show_result", { resultId });
  assert.doesNotMatch(text, /UNTRUSTED DATA/);
  const view = { ticket: meta[TICKET_META_KEY], page: 0 };
  const shown = await call(host, "read_view", view);
  assert.equal(shown.meta[PAGE_META_KEY].rows.length, 1);
  const stranger = await open((await pair("Stranger")).start);
  assert.equal((await call(stranger, "read_view", view)).code, "RESULT_EXPIRED");

  await app.request({ kind: "revokeGrant", grantId: grant.id });
  const ended = await call(host, "read_view", view);
  assert.equal(ended.failed, true);
  assert.equal(ended.meta, undefined);
  assert.equal((await call(host, "show_result", { resultId })).failed, true);
  const asked = read(host);
  await answer(false);
  assert.equal((await asked).code, "PERMISSION_DENIED");
  assert.equal((await read(host, "delete from accounts")).failed, true);

  await app.request({ kind: "removeClient", clientId: client.id });
  assert.equal(existsSync(ticket), false);
  assert.equal((await call(host, "list_targets")).code, "NOT_PAIRED");
  for (const line of [...host.lines, host.stderr]) assert.ok(!line.includes(key));
});

it("finds Mirno again after it was closed, and starts without access", async () => {
  const client = await pair("Later");
  const host = await open(client.start);
  const first = read(host);
  await answer(true);
  assert.equal((await first).failed, false);

  await app.quit();
  assert.equal((await call(host, "list_targets")).code, "APP_NOT_RUNNING");
  app = await app.reopen(binary);
  assert.equal((await call(host, "list_targets")).failed, false);
  const asked = read(host);
  await answer(false);
  assert.equal((await asked).code, "PERMISSION_DENIED");
});

it("stops a call the host cancels, and keeps the question for the next try", async () => {
  const client = await pair("Impatient");
  const host = await open(client.start);
  // The server does not answer a call that was cancelled, so this one never ends well.
  read(host).catch(() => undefined);
  const { request } = await app.nextAgent("accessRequested");
  host.notify("notifications/cancelled", { requestId: host.lastId, reason: "timeout" });
  const again = read(host);
  await app.request({
    kind: "resolveAccess",
    accessRequestId: request.id,
    allow: true,
    deniedColumns: [],
  });
  assert.equal((await again).failed, false);
});
