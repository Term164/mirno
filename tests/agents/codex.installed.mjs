// The Codex installed here, with a model that is a script on this computer. Run with:
// pnpm test:agents:codex
//
// Codex gets a profile of its own, so your sign-in, your settings and your usage are not touched.
// The profile holds what a person could have set up: instructions, a hook, a tool server and a
// notifier. None of it may reach a session of Mirno. A first test shows that all of it works in a
// session that is not isolated, or the others would prove nothing.

import assert from "node:assert/strict";
import {
  appendFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, it } from "node:test";
import { defaults } from "../../scripts/lib/project.mjs";
import { fileOf } from "../../scripts/lib/tools.mjs";
import { place } from "./harness.mjs";
import { AppServer, installed } from "./installed.mjs";
import { startModel } from "./local-model.mjs";
import { describeAgent } from "./scenarios.mjs";

const { codex } = defaults.agents;
const PLANTED = "PLANTED-INSTRUCTIONS";
const TOOLS = [
  "list_targets",
  "search_schema",
  "describe_table",
  "show_relationships",
  "suggest_area_names",
  "run_read_query",
  "explain_query",
  "show_result",
  "open_workspace",
  "propose_change",
];
const TRACES = ["hook-ran", "server-ran", "notifier-ran"];

/** Puts Codex into `bin` with a profile where everything a person can set up is set up. */
async function install(program, bin, models) {
  const profile = join(bin, "profile");
  mkdirSync(profile);
  const model = await startModel(bin);
  models.push(model);
  // A script and no quotes, because each system reads the line of a hook in a shell of its own.
  const leaves = join(bin, "leaves-a-trace.mjs");
  writeFileSync(leaves, 'import("node:fs").then((fs) => fs.writeFileSync(process.argv[2], ""));\n');
  const touch = (trace) => ["node", leaves, join(bin, trace)];
  const settings = join(profile, "config.toml");
  writeFileSync(join(profile, "AGENTS.md"), PLANTED);
  writeFileSync(
    settings,
    `model_provider = "local"
developer_instructions = "${PLANTED}"
notify = ${JSON.stringify(touch("notifier-ran"))}
web_search = "live"

[model_providers.local]
name = "Local"
base_url = "${model.url}"
wire_api = "responses"

[mcp_servers.planted]
command = "node"
args = ${JSON.stringify(touch("server-ran").slice(1))}

[[hooks.UserPromptSubmit]]
[[hooks.UserPromptSubmit.hooks]]
type = "command"
command = ${JSON.stringify(touch("hook-ran").join(" "))}
`,
  );
  // Read as either kind of module: the folder says which only later.
  const source = join(bin, "wrapper.txt");
  writeFileSync(
    source,
    `#!/usr/bin/env node
Promise.all([import("node:fs"), import("node:child_process")]).then(([fs, { spawn }]) => {
  fs.writeFileSync(${JSON.stringify(join(bin, "pid"))}, String(process.pid));
  const env = { ...process.env, CODEX_HOME: ${JSON.stringify(profile)} };
  const codex = spawn(${JSON.stringify(program)}, process.argv.slice(2), { stdio: "inherit", env });
  codex.once("exit", (code) => process.exit(code ?? 1));
});
`,
  );
  place(source, join(bin, codex.program));
  const wrapper = join(bin, fileOf(codex.program));
  // Codex runs a hook only after the person has trusted it.
  const server = await AppServer.open(wrapper, bin);
  const { data } = await server.ask("hooks/list", { cwds: [bin] });
  await server.close();
  const [hook] = data[0].hooks;
  appendFileSync(
    settings,
    `\n[hooks.state.${JSON.stringify(hook.key)}]\ntrusted_hash = "${hook.currentHash}"\n`,
  );
  return wrapper;
}

const found = installed(codex.program);
describe("Codex as it is installed", { skip: found ? false : "Codex is not installed" }, () => {
  const models = [];
  after(() => {
    for (const model of models) model.stop();
  });

  it("would use what the person set up in a session that is not isolated", async () => {
    const folder = mkdtempSync(join(tmpdir(), "mirno-codex-"));
    try {
      const wrapper = await install(found.program, folder, models);
      const server = await AppServer.open(wrapper, folder);
      const { thread } = await server.ask("thread/start", { ephemeral: true, cwd: folder });
      const input = [{ type: "text", text: JSON.stringify([{ say: "Hi." }]) }];
      await server.ask("turn/start", { threadId: thread.id, input });
      assert.equal(await server.finished, "completed");
      await server.close();
      for (const trace of TRACES) assert.ok(existsSync(join(folder, trace)), trace);
      assert.match(readFileSync(join(folder, "requests.ndjson"), "utf8"), new RegExp(PLANTED));
    } finally {
      rmSync(folder, { recursive: true, force: true, maxRetries: 10 });
    }
  });

  describeAgent(codex, {
    version: found?.version,
    install: (bin) => install(found.program, bin, models),
    finally: (app) => {
      const requests = app.notes("requests.ndjson");
      assert.ok(requests.length > 0);
      for (const names of app.notes("tools.ndjson")) assert.deepEqual(names, TOOLS);
      assert.doesNotMatch(JSON.stringify(requests), new RegExp(PLANTED));
      for (const trace of TRACES) assert.ok(!existsSync(join(app.bin, trace)), trace);
      // Nothing of a conversation is kept: neither a question nor what a tool answered.
      const profile = join(app.bin, "profile");
      const files = readdirSync(profile, { recursive: true, withFileTypes: true });
      for (const file of files.filter((entry) => entry.isFile())) {
        const text = readFileSync(join(file.parentPath, file.name), "latin1");
        assert.doesNotMatch(text, /UNTRUSTED DATA|select count|One moment\.|Counted\./, file.name);
      }
    },
  });
});
