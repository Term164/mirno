// The programs installed on this computer, spoken to the way another app speaks to them.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { fileOf } from "../../scripts/lib/tools.mjs";
import { JsonLines } from "../lib/json-lines.mjs";

/** The program with this name on this computer, and its version. */
export function installed(name) {
  try {
    const [find, args] =
      process.platform === "win32"
        ? ["where.exe", [fileOf(name)]]
        : ["/bin/sh", ["-c", `command -v ${name}`]];
    const found = execFileSync(find, args, {
      encoding: "utf8",
      stdio: ["ignore", "pipe", "ignore"],
    });
    const program = found.split(/\r?\n/)[0];
    const version = execFileSync(program, ["--version"], { encoding: "utf8" }).trim();
    return { program, version: /\d+\.\d+\.\d+\S*/.exec(version)[0] };
  } catch {
    return null;
  }
}

/** A `codex app-server` that is spoken to directly. */
export class AppServer {
  #program;
  #requests = 0;
  finished;
  /** What came of each step of a turn. */
  items = [];

  constructor(program, folder, env) {
    let finish;
    this.finished = new Promise((done) => (finish = done));
    this.#program = new JsonLines(program, ["app-server"], {
      cwd: folder,
      env,
      // What it asks for itself has an id of its own.
      idOf: ({ id, method }) => (method === undefined ? id : undefined),
      onOther: ({ method, params }) => {
        if (method === "turn/completed") finish(params.turn.status);
        else if (method === "item/completed") this.items.push(params.item);
      },
    });
  }

  async ask(method, params) {
    this.#requests += 1;
    const id = this.#requests;
    const { result, error } = await this.#program.ask(id, { id, method, params });
    assert.equal(error, undefined, `${method}: ${JSON.stringify(error)}`);
    return result;
  }

  static async open(program, folder, { env = process.env, extensions } = {}) {
    const server = new AppServer(program, folder, env);
    await server.ask("initialize", {
      clientInfo: { name: "mirno-tests", version: "1" },
      capabilities: { experimentalApi: true, ...(extensions && { extensions }) },
    });
    server.#program.send({ method: "initialized" });
    return server;
  }

  close() {
    return this.#program.close();
  }
}
