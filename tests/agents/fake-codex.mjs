#!/usr/bin/env node
// Stands in for `codex app-server`, with the messages version 0.180.0 sends. The steps it takes are
// described in `scenarios.mjs`.

import { appendFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
if (process.argv[2] === "--version") {
  console.log("codex-cli 0.180.0");
  process.exit(0);
}

const note = (name, value) => appendFileSync(join(here, name), `${JSON.stringify(value)}\n`);
const send = (message) => process.stdout.write(`${JSON.stringify(message)}\n`);
const calls = new Map();

function call(tool, args) {
  const id = calls.size;
  const params = { threadId: "t1", turnId: "u1", callId: `c${id}`, namespace: null, tool };
  send({ method: "item/started", params: { item: { type: "dynamicToolCall", tool } } });
  return new Promise((done) => {
    calls.set(id, done);
    send({ id, method: "item/tool/call", params: { ...params, arguments: args } });
  });
}

async function answer(question) {
  for (const step of JSON.parse(question.split("\n").at(-1))) {
    if (step.say) {
      send({ method: "item/started", params: { item: { type: "agentMessage" } } });
      send({ method: "item/agentMessage/delta", params: { delta: step.say } });
    } else {
      const { contentItems, success } = await call(step.call, step.arguments);
      note("heard.ndjson", { text: contentItems[0].text, refused: !success });
    }
  }
  send({ method: "turn/completed", params: { turn: { status: "completed", error: null } } });
}

let chosen = null;
const requests = {
  initialize: () => ({}),
  "account/read": () => ({ account: { type: "chatgpt" }, requiresOpenaiAuth: true }),
  "model/list": () => ({
    data: [
      {
        model: "stand-in",
        displayName: "Stand-in",
        isDefault: true,
        supportedReasoningEfforts: [{ reasoningEffort: "low" }],
      },
    ],
  }),
  "thread/start": ({ isolatedDynamicTools, ephemeral, dynamicTools, model }) => {
    chosen = model;
    writeFileSync(join(here, "pid"), String(process.pid));
    note(
      "tools.ndjson",
      dynamicTools.map((tool) => tool.name),
    );
    return { isolatedDynamicTools, instructionSources: [], thread: { id: "t1", ephemeral } };
  },
  "turn/start": ({ input, effort }) => {
    note("chosen.ndjson", { model: chosen, effort });
    note("questions.ndjson", input[0].text);
    void answer(input[0].text);
    return {};
  },
};

for await (const line of createInterface({ input: process.stdin })) {
  const { id, method, params, result } = JSON.parse(line);
  if (method === undefined) calls.get(id)(result);
  else if (id !== undefined) send({ id, result: requests[method](params) });
}
process.exit(0);
