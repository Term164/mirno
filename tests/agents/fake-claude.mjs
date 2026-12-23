#!/usr/bin/env node
// Stands in for Claude Code. It starts the tool server it is given, exactly like the real one,
// and then does what the question says. The steps are described in `scenarios.mjs`.

import { spawn } from "node:child_process";
import { appendFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const [first] = process.argv.slice(2);
if (first === "--version") {
  console.log("2.1.356 (Claude Code)");
  process.exit(0);
}
if (first === "auth") {
  console.log(JSON.stringify({ loggedIn: true }));
  process.exit(0);
}

const emit = (line) => process.stdout.write(`${JSON.stringify(line)}\n`);
const event = (value) => emit({ type: "stream_event", event: value });
const lines = createInterface({ input: process.stdin })[Symbol.asyncIterator]();
const question = JSON.parse((await lines.next()).value).message.content[0].text;
writeFileSync(join(here, "pid"), String(process.pid));
appendFileSync(join(here, "questions.ndjson"), `${JSON.stringify(question)}\n`);

const config = JSON.parse(process.argv[process.argv.indexOf("--mcp-config") + 1]);
const [[name, server]] = Object.entries(config.mcpServers);
const tools = spawn(server.command, server.args, { stdio: ["pipe", "pipe", "ignore"] });
const answers = createInterface({ input: tools.stdout })[Symbol.asyncIterator]();
let id = 0;
async function ask(method, params) {
  id += 1;
  tools.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", id, method, params })}\n`);
  for (;;) {
    const message = JSON.parse((await answers.next()).value);
    if (message.id === id) return message.result ?? { isError: true, error: message.error };
  }
}
await ask("initialize", {
  protocolVersion: "2025-11-25",
  capabilities: {},
  clientInfo: { name: "fake", version: "1" },
});
tools.stdin.write(`${JSON.stringify({ jsonrpc: "2.0", method: "notifications/initialized" })}\n`);
const listed = (await ask("tools/list")).tools;
appendFileSync(join(here, "tools.ndjson"), `${JSON.stringify(listed.map((tool) => tool.name))}\n`);
emit({
  type: "system",
  subtype: "init",
  tools: listed.map((tool) => `mcp__${name}__${tool.name}`),
  mcp_servers: [{ name, status: "connected" }],
});

for (const step of JSON.parse(question.split("\n").at(-1))) {
  if (step.say) {
    event({ type: "content_block_start", content_block: { type: "text", text: "" } });
    event({ type: "content_block_delta", delta: { type: "text_delta", text: step.say } });
  } else {
    const block = { type: "tool_use", name: `mcp__${name}__${step.call}` };
    event({ type: "content_block_start", content_block: block });
    const result = await ask("tools/call", { name: step.call, arguments: step.arguments });
    // The real one hands anything beside `content` to the model as well, so it must not be there.
    const more = Object.keys(result).filter((key) => key !== "content" && key !== "isError");
    if (more.length > 0 && !result.isError) throw new Error(`the model would get ${more}`);
    const heard = { text: result.content?.[0].text ?? "", refused: Boolean(result.isError) };
    appendFileSync(join(here, "heard.ndjson"), `${JSON.stringify(heard)}\n`);
  }
}
emit({ type: "result", subtype: "success", is_error: false, api_error_status: null });
tools.stdin.end();
