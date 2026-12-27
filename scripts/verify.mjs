#!/usr/bin/env node
// Runs the checks that have to pass before a merge, and prints the output of those that fail.
//
//   pnpm verify [web] [licenses] [rust] [tools] [servers] [installed]
//
// web        Format, types, component tests, the builds of the window and the website, and the
//            bundled view.
// licenses   What ships from others: its licenses, and the notices about it. Also what a release
//            has to agree on, such as its number.
// rust       Generated contracts, Clippy and the Rust tests.
// tools      The programs as others start them: MCP, agents, and the two services compared.
// servers    The tests on PostgreSQL and MySQL. Needs Docker.
// installed  The Claude Code and Codex installed here, with a script as their model. No account.
//
// Without a name it runs web, licenses, rust and tools. Cargo runs one command at a time, so its
// checks wait for each other. The rest runs beside them.

import { spawn } from "node:child_process";
import { failAs, root } from "./lib/project.mjs";
import { buildTools } from "./lib/tools.mjs";

const GROUPS = {
  web: {
    beside: ["pnpm format:check", "pnpm check", "pnpm test", "pnpm build:web", "pnpm build:site"],
  },
  licenses: { beside: ["pnpm licenses:check", "pnpm test:licenses", "pnpm test:release"] },
  rust: {
    inTurn: ["pnpm contracts:check", "pnpm lint:rust", "pnpm test:rust"],
  },
  tools: { withPrograms: ["pnpm test:mcp", "pnpm test:agents", "pnpm test:parity"] },
  servers: { inTurn: ["pnpm test:servers"] },
  installed: { withPrograms: ["pnpm test:agents:codex", "pnpm test:agents:views"] },
};
const USUAL = ["web", "licenses", "rust", "tools"];

const names = process.argv.slice(2);
const unknown = names.find((name) => !(name in GROUPS));
if (unknown) failAs("verify")(`use ${Object.keys(GROUPS).join(", ")}, not ${unknown}`);
const groups = (names.length > 0 ? names : USUAL).map((name) => GROUPS[name]);
const all = (kind) => groups.flatMap((group) => group[kind] ?? []);

const failed = [];

function run(command) {
  const started = Date.now();
  const child = spawn(command, { cwd: root, shell: true, stdio: ["ignore", "pipe", "pipe"] });
  let output = "";
  for (const stream of [child.stdout, child.stderr])
    stream.setEncoding("utf8").on("data", (text) => (output += text));
  return new Promise((done) => {
    child.once("error", (error) => (output += error.message));
    child.once("close", (code) => {
      const seconds = Math.round((Date.now() - started) / 1000);
      if (code !== 0) {
        failed.push(command);
        process.stdout.write(output);
      }
      process.stdout.write(`${code === 0 ? "passed" : "FAILED"}  ${command}  ${seconds} s\n`);
      done();
    });
  });
}

const beside = all("beside").map(run);
for (const command of all("inTurn")) await run(command);
const withPrograms = all("withPrograms");
if (withPrograms.length > 0) {
  buildTools();
  await Promise.all(withPrograms.map(run));
}
await Promise.all(beside);
if (failed.length > 0) failAs("verify")(`failed: ${failed.join(", ")}`);
