// The view of a result in the Claude Code and the Codex installed here, each paired with the real
// service. Run with: pnpm test:agents:views
//
// The test stands where T3 Code stands: it runs the program, reads what the program tells it, and
// makes the calls of the view. The model is a script on this computer. Each program gets an empty
// profile, so your sign-in, your settings and your usage are not touched.
//
// What has to hold is not up to Mirno alone: no row, no ticket and no tool for views may reach the
// model. Run it after an update of either program.

import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createInterface } from "node:readline";
import { after, before, it } from "node:test";
import { PAGE_META_KEY, TICKET_META_KEY, UI_EXTENSION, UI_MIME, UI_URI } from "../mcp/harness.mjs";
import { App, build, defaults } from "./harness.mjs";
import { AppServer, installed } from "./installed.mjs";
import { startMessagesModel, startModel } from "./local-model.mjs";

const SERVER = "mirno";
const PROJECT = "prj_lumen";
/** The value is put together by the database, so that it is in no text but a row. */
const SQL = "select 'ROW-' || (40 + count(*) * 0 + 2) as mark from accounts";
const ROW = "ROW-42";

let app;
before(async () => {
  app = await App.start(build());
});
after(() => app?.stop());

/** What a program needs to run on its own. Nothing of the person is in it. */
const bare = (home) => ({ PATH: process.env.PATH, TMPDIR: process.env.TMPDIR, HOME: home });

const notes = (folder, name) =>
  readFileSync(join(folder, name), "utf8").trim().split("\n").map(JSON.parse);

/** Claude Code as an app runs it. */
class Claude {
  static id = "claudeCode";
  #child;
  #waiting = new Map();
  #messages = [];
  #requests = 0;
  #finished;

  static async open(program, folder, start) {
    const self = new Claude();
    self.model = await startMessagesModel(folder);
    const servers = { [SERVER]: { command: start.program, args: start.arguments } };
    self.#child = spawn(
      program,
      [
        ...["-p", "--verbose", "--input-format", "stream-json", "--output-format", "stream-json"],
        ...["--strict-mcp-config", "--mcp-config", JSON.stringify({ mcpServers: servers })],
        ...["--allowedTools", `mcp__${SERVER}`],
      ],
      {
        cwd: folder,
        env: {
          ...bare(folder),
          CLAUDE_CONFIG_DIR: join(folder, "profile"),
          ANTHROPIC_BASE_URL: self.model.url,
          ANTHROPIC_API_KEY: "a-script-needs-no-key",
          CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC: "1",
          DISABLE_AUTOUPDATER: "1",
          ENABLE_TOOL_SEARCH: "false",
        },
        stdio: ["pipe", "pipe", "ignore"],
      },
    );
    let finish;
    self.#finished = new Promise((done) => (finish = done));
    createInterface({ input: self.#child.stdout }).on("line", (line) => {
      const message = JSON.parse(line);
      self.#messages.push(message);
      if (message.type === "result") finish(message);
      if (message.type === "control_response")
        self.#waiting.get(message.response.request_id)?.(message.response);
    });
    await self.#control({ subtype: "initialize" });
    await self.#connected();
    return self;
  }

  #send(message) {
    this.#child.stdin.write(`${JSON.stringify(message)}\n`);
  }

  async #control(request) {
    this.#requests += 1;
    const request_id = `test-${this.#requests}`;
    const answer = new Promise((done) => this.#waiting.set(request_id, done));
    this.#send({ type: "control_request", request_id, request });
    const { subtype, response, error } = await answer;
    assert.equal(subtype, "success", error);
    return response;
  }

  async #connected() {
    for (;;) {
      const { mcpServers } = await this.#control({ subtype: "mcp_status" });
      const { status } = mcpServers.find(({ name }) => name === SERVER);
      if (status === "connected") return;
      assert.equal(status, "pending");
      await new Promise((done) => setTimeout(done, 100));
    }
  }

  /** A call the program makes for the app. The model does not hear of it. */
  async call(tool, args) {
    const name = `mcp__${SERVER}__${tool}`;
    const request = { subtype: "mcp_call", tool: name, arguments: args };
    return this.#control({ ...request, result_not_for_model: true });
  }

  async resource(uri) {
    return this.#control({ subtype: "mcp_read_resource", serverName: SERVER, uri });
  }

  /** Lets the model call a tool. Resolves to the answer as the program gives it to the app. */
  async letModelCall(tool, args) {
    const steps = [{ call: `mcp__${SERVER}__${tool}`, arguments: args }];
    const content = JSON.stringify(steps);
    this.#send({ type: "user", message: { role: "user", content }, parent_tool_use_id: null });
    const { is_error } = await this.#finished;
    assert.equal(is_error, false);
    return this.#messages.find((message) => message.tool_use_result)?.tool_use_result;
  }

  async close() {
    const left = new Promise((done) => this.#child.once("exit", done));
    this.#child.stdin.end();
    await left;
    this.model.stop();
  }
}

/** Codex as an app runs it. */
class Codex {
  static id = "codex";
  #server;
  #thread;

  static async open(program, folder, start) {
    const self = new Codex();
    self.model = await startModel(folder);
    writeFileSync(
      join(folder, "config.toml"),
      `model_provider = "local"
approval_policy = "never"

[model_providers.local]
name = "Local"
base_url = "${self.model.url}"
wire_api = "responses"

[mcp_servers.${SERVER}]
command = ${JSON.stringify(start.program)}
args = ${JSON.stringify(start.arguments)}
default_tools_approval_mode = "approve"
`,
    );
    self.#server = await AppServer.open(program, folder, {
      env: { ...bare(folder), CODEX_HOME: folder },
      extensions: { [UI_EXTENSION]: { mimeTypes: [UI_MIME] } },
    });
    const { thread } = await self.#server.ask("thread/start", { cwd: folder });
    self.#thread = thread.id;
    return self;
  }

  call(tool, args) {
    const call = { threadId: this.#thread, server: SERVER, tool, arguments: args };
    return this.#server.ask("mcpServer/tool/call", call);
  }

  resource(uri) {
    const read = { threadId: this.#thread, server: SERVER, uri };
    return this.#server.ask("mcpServer/resource/read", read);
  }

  /**
   * The model of Codex reaches tools through a script. This one says all that a script can see:
   * the whole answer, and the name of every tool, since Codex does not describe them all.
   */
  async letModelCall(tool, args) {
    const input = `text(ALL_TOOLS.map(({ name }) => name).join(" "));
text(JSON.stringify(await tools.mcp__${SERVER}__${tool}(${JSON.stringify(args)})));`;
    const text = JSON.stringify([{ call: "exec", input }, { say: "Done." }]);
    await this.#server.ask("turn/start", {
      threadId: this.#thread,
      input: [{ type: "text", text }],
    });
    assert.equal(await this.#server.finished, "completed");
    const item = this.#server.items.find(({ type }) => type === "mcpToolCall");
    assert.equal(item?.mcpAppResourceUri, UI_URI);
    return item.result;
  }

  async close() {
    await this.#server.close();
    this.model.stop();
  }
}

for (const Program of [Claude, Codex]) {
  const { program, name } = defaults.agents[Program.id];
  const found = installed(program);
  const skip = found ? false : `${name} is not installed`;

  it(
    `shows a view in ${name} ${found?.version} and keeps it from the model`,
    { skip },
    async () => {
      const folder = mkdtempSync(join(tmpdir(), "mirno-views-"));
      const { client } = await app.request({ kind: "pairClient", projectId: PROJECT, name });
      const host = await Program.open(found.program, folder, client.start);
      try {
        const query = { connectionId: "con_lumen_production", sql: SQL, title: "Marks" };
        const reading = host.call("run_read_query", query);
        const { request } = await app.nextAgent("accessRequested");
        const allow = { accessRequestId: request.id, allow: true, deniedColumns: [] };
        await app.request({ kind: "resolveAccess", ...allow });
        const { text } = (await reading).content[0];
        const resultId = /Result id: (\S+)\./.exec(text)[1];

        const { contents } = await host.resource(UI_URI);
        assert.equal(contents[0].mimeType, UI_MIME);

        const shown = await host.letModelCall("show_result", { resultId });
        const ticket = shown._meta[TICKET_META_KEY];
        assert.ok(ticket, "the program hands the ticket to the app");
        assert.ok(!JSON.stringify(shown).includes(ROW), "an app may keep this answer");

        const page = (await host.call("read_view", { ticket, page: 0 }))._meta[PAGE_META_KEY];
        assert.equal(page.rows[0][0].v, ROW);

        const heard = JSON.stringify(notes(folder, "requests.ndjson"));
        assert.match(heard, /The result is now shown in Mirno/);
        assert.match(heard, /open_workspace/, "the tools for a model are offered");
        for (const kept of [ROW, ticket, "read_view", TICKET_META_KEY]) {
          assert.ok(!heard.includes(kept), `the model was given ${kept}`);
        }
      } finally {
        await host.close();
        rmSync(folder, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
      }
    },
  );
}
