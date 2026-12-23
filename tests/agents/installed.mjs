// The programs installed on this computer, spoken to the way another app speaks to them.

import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { createInterface } from "node:readline";

/** The program with this name on this computer, and its version. */
export function installed(name) {
  try {
    const program = execFileSync("/bin/sh", ["-c", `command -v ${name}`], {
      encoding: "utf8",
    }).trim();
    const version = execFileSync(program, ["--version"], { encoding: "utf8" }).trim();
    return { program, version: /\d+\.\d+\.\d+\S*/.exec(version)[0] };
  } catch {
    return null;
  }
}

/** A `codex app-server` that is spoken to directly. */
export class AppServer {
  #child;
  #waiting = new Map();
  #requests = 0;
  finished;
  /** What came of each step of a turn. */
  items = [];

  constructor(program, folder, env) {
    this.#child = spawn(program, ["app-server"], {
      cwd: folder,
      env,
      stdio: ["pipe", "pipe", "ignore"],
    });
    let finish;
    this.finished = new Promise((done) => (finish = done));
    createInterface({ input: this.#child.stdout }).on("line", (line) => {
      const message = JSON.parse(line);
      if (message.method === "turn/completed") finish(message.params.turn.status);
      else if (message.method === "item/completed") this.items.push(message.params.item);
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

  static async open(program, folder, { env = process.env, extensions } = {}) {
    const server = new AppServer(program, folder, env);
    await server.ask("initialize", {
      clientInfo: { name: "mirno-tests", version: "1" },
      capabilities: { experimentalApi: true, ...(extensions && { extensions }) },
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
