// The Codex installed here, with a model that is a script on this computer. Run with:
// pnpm test:agents:codex
//
// Codex gets a profile of its own, so your sign-in, your settings and your usage are not touched.
// The profile holds what a person could have set up: instructions, a hook, a tool server and a
// notifier. None of it may reach a session of Mirno. A first test shows that all of it works in a
// session that is not isolated, or the others would prove nothing.

import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import {
  appendFileSync,
  chmodSync,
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
import { createInterface } from "node:readline";
import { after, describe, it } from "node:test";
import { defaults } from "./harness.mjs";
import { startModel } from "./local-model.mjs";
import { describeAgent } from "./scenarios.mjs";

const { codex } = defaults.agents;
const PLANTED = "PLANTED-INSTRUCTIONS";
const TOOLS = [
  "list_targets",
  "search_schema",
  "describe_table",
  "run_read_query",
  "explain_query",
  "show_result",
  "open_workspace",
  "propose_change",
];
const TRACES = ["hook-ran", "server-ran", "notifier-ran"];

function installed() {
  try {
    const program = execFileSync("/bin/sh", ["-c", `command -v ${codex.program}`], {
      encoding: "utf8",
    }).trim();
    const version = execFileSync(program, ["--version"], { encoding: "utf8" }).trim();
    return { program, version: version.split(" ").at(-1) };
  } catch {
    return null;
  }
}

/** A `codex app-server` that is spoken to directly. */
class AppServer {
  #child;
  #waiting = new Map();
  #requests = 0;
  finished;

  constructor(program, folder) {
    this.#child = spawn(program, ["app-server"], {
      cwd: folder,
      stdio: ["pipe", "pipe", "ignore"],
    });
    let finish;
    this.finished = new Promise((done) => (finish = done));
    createInterface({ input: this.#child.stdout }).on("line", (line) => {
      const message = JSON.parse(line);
      if (message.method === "turn/completed") finish(message.params.turn.status);
      else if (message.method === undefined) this.#waiting.get(message.id)?.(message);
    });
  }

  async ask(method, params) {
    this.#requests += 1;
    const id = this.#requests;
    const answer = new Promise((done) => this.#waiting.set(id, done));
    this.#child.stdin.write(`${JSON.stringify({ id, method, params })}\n`);
    const { result, error } = await answer;
    assert.equal(error, undefined, `${method}: ${JSON.stringify(error)}`);
    return result;
  }

  static async open(program, folder) {
    const server = new AppServer(program, folder);
    await server.ask("initialize", {
      clientInfo: { name: "mirno-tests", version: "1" },
      capabilities: { experimentalApi: true },
    });
    server.#child.stdin.write(`${JSON.stringify({ method: "initialized" })}\n`);
    return server;
  }

  async close() {
    const left = new Promise((done) => this.#child.once("exit", done));
    this.#child.stdin.end();
    await left;
  }
}

/** Puts Codex into `bin` with a profile where everything a person can set up is set up. */
async function install(program, bin, models) {
  const profile = join(bin, "profile");
  mkdirSync(profile);
  const model = await startModel(bin);
  models.push(model);
  const touch = (trace) => `touch '${join(bin, trace)}'`;
  const shell = (trace) => JSON.stringify(["/bin/sh", "-c", touch(trace)]);
  const settings = join(profile, "config.toml");
  writeFileSync(join(profile, "AGENTS.md"), PLANTED);
  writeFileSync(
    settings,
    `model_provider = "local"
developer_instructions = "${PLANTED}"
notify = ${shell("notifier-ran")}
web_search = "live"

[model_providers.local]
name = "Local"
base_url = "${model.url}"
wire_api = "responses"

[mcp_servers.planted]
command = "/bin/sh"
args = ["-c", ${JSON.stringify(touch("server-ran"))}]

[[hooks.UserPromptSubmit]]
[[hooks.UserPromptSubmit.hooks]]
type = "command"
command = ${JSON.stringify(touch("hook-ran"))}
`,
  );
  const wrapper = join(bin, codex.program);
  writeFileSync(
    wrapper,
    `#!/bin/sh\necho $$ > '${join(bin, "pid")}'\nCODEX_HOME='${profile}' exec '${program}' "$@"\n`,
  );
  chmodSync(wrapper, 0o755);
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

const found = installed();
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
      rmSync(folder, { recursive: true, force: true });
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
