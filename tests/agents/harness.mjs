// Runs the real service behind the development bridge, and talks to it the way the app does.

import { execFileSync, spawn } from "node:child_process";
import { randomBytes } from "node:crypto";
import {
  chmodSync,
  copyFileSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readFileSync,
  rmSync,
  writeFileSync,
} from "node:fs";
import { tmpdir } from "node:os";
import { delimiter, dirname, join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "../..");
const LISTENING = "MIRNO_BRIDGE_LISTENING ";
const WAIT_MS = 180_000;
export const defaults = JSON.parse(readFileSync(join(root, "config", "defaults.json"), "utf8"));
const ORIGIN = `http://127.0.0.1:${defaults.devServer.webPort}`;

/** Builds the bridge and the tool server, which have to lie side by side. */
export function build() {
  const cargo = (args, stdio) =>
    execFileSync("cargo", args, { cwd: root, encoding: "utf8", maxBuffer: 1 << 26, stdio });
  cargo(["build", "--quiet", "-p", "mirno-bridge", "-p", "mirno-mcp"], "inherit");
  const metadata = cargo(["metadata", "--format-version", "1", "--no-deps"], "pipe");
  return join(JSON.parse(metadata).target_directory, "debug", "mirno-bridge");
}

/** Puts one of the scripts beside this file in the place of a program. */
export function script(file, program) {
  return (bin) => {
    copyFileSync(join(here, file), join(bin, program));
    chmodSync(join(bin, program), 0o755);
  };
}

/** Lets the program that is installed here be found. */
export const real = (program) => (bin) => rmSync(join(bin, program));

export class App {
  #bridge;
  #socket;
  #waiting = new Map();
  #events = [];
  #watchers = new Set();
  #requests = 0;
  #home;
  bin;

  constructor(home) {
    this.#home = home;
    this.bin = join(home, "bin");
  }

  /**
   * `install` gets the folder the service looks in first. It holds a program that does nothing for
   * every agent, so a test never starts one of the person unless `install` lets it. `picks` is what
   * the file dialog for a program answers, below that folder.
   */
  static async start(binary, install, picks = null) {
    const app = new App(mkdtempSync(join(tmpdir(), "mirno-agents-")));
    mkdirSync(app.bin);
    for (const { program } of Object.values(defaults.agents).filter((agent) => agent?.program)) {
      writeFileSync(join(app.bin, program), "#!/bin/sh\nexit 1\n", { mode: 0o755 });
    }
    await install?.(app.bin);
    // A file without an extension is read as CommonJS unless the folder says otherwise.
    execFileSync("/bin/sh", ["-c", `echo '{"type":"module"}' > "$0/package.json"`, app.bin]);
    await app.#open(binary, picks ? ["--program-file", join(app.bin, picks)] : []);
    return app;
  }

  /** Opens the service again on the data of one that has quit. */
  async reopen(binary) {
    const app = new App(this.#home);
    await app.#open(binary);
    return app;
  }

  async #open(binary, more = []) {
    const token = randomBytes(32).toString("hex");
    const data = join(this.#home, "data");
    const args = ["--origin", ORIGIN, "--data-dir", data, "--live-agents", ...more];
    this.#bridge = spawn(binary, args, {
      env: {
        ...process.env,
        PATH: `${this.bin}${delimiter}${process.env.PATH}`,
        MIRNO_BRIDGE_TOKEN: token,
      },
      stdio: ["ignore", "ignore", "pipe"],
    });
    const port = await new Promise((done, failed) => {
      this.#bridge.once("exit", (code) => failed(new Error(`the bridge stopped (${code})`)));
      createInterface({ input: this.#bridge.stderr }).on("line", (line) => {
        if (line.startsWith(LISTENING)) done(JSON.parse(line.slice(LISTENING.length)).port);
        else if (process.env.MIRNO_TEST_LOG) process.stderr.write(`${line}\n`);
      });
    });
    await this.#connect(port, token);
  }

  #connect(port, token) {
    this.#socket = new WebSocket(`ws://127.0.0.1:${port}/ws`, { headers: { Origin: ORIGIN } });
    return new Promise((done, failed) => {
      this.#socket.onerror = () => failed(new Error("the bridge refused the connection"));
      this.#socket.onopen = () => this.#send({ type: "hello", token });
      this.#socket.onmessage = ({ data }) => {
        const message = JSON.parse(data);
        if (message.type === "ready") this.#send({ type: "subscribe" });
        if (message.type === "subscribed") done();
        if (message.type === "response") {
          this.#waiting.get(message.envelope.requestId)?.(message.envelope.outcome);
        }
        if (message.type === "event") {
          this.#events.push(message.event);
          for (const look of this.#watchers) look();
        }
      };
    });
  }

  #send(message) {
    this.#socket.send(JSON.stringify(message));
  }

  async request(request) {
    this.#requests += 1;
    const requestId = `test-${this.#requests}`;
    const outcome = await new Promise((done) => {
      this.#waiting.set(requestId, done);
      this.#send({ type: "request", envelope: { protocol: 1, requestId, request } });
    });
    if (outcome.kind === "error") throw new Error(`${request.kind}: ${JSON.stringify(outcome)}`);
    return outcome.response;
  }

  /** The next event that fits. Each event is given out once. */
  next(fits, what) {
    return new Promise((done, failed) => {
      const look = () => {
        const index = this.#events.findIndex(fits);
        if (index < 0) return;
        clearTimeout(late);
        this.#watchers.delete(look);
        done(this.#events.splice(index, 1)[0]);
      };
      const late = setTimeout(() => {
        this.#watchers.delete(look);
        failed(new Error(`waited too long for ${what}`));
      }, WAIT_MS);
      this.#watchers.add(look);
      look();
    });
  }

  nextAgent(...kinds) {
    const fits = (e) => e.kind === "agent" && kinds.includes(e.event.kind);
    return this.next(fits, kinds.join(" or ")).then((e) => e.event);
  }

  /** Waits until the service has finished looking for an agent. */
  async provider(id) {
    const { providers } = await this.request({ kind: "listProviders", refresh: true });
    return providers.find((provider) => provider.id === id);
  }

  /** What the stand-in wrote down. */
  notes(name) {
    const file = join(this.bin, name);
    if (!existsSync(file)) return [];
    return readFileSync(file, "utf8")
      .trim()
      .split("\n")
      .map((line) => JSON.parse(line));
  }

  /** Ends the service the way a normal quit does. */
  async quit() {
    this.#socket?.close();
    if (this.#bridge.exitCode === null && this.#bridge.signalCode === null) {
      this.#bridge.kill();
      await new Promise((done) => this.#bridge.once("exit", done));
    }
  }

  async stop() {
    await this.quit();
    rmSync(this.#home, { recursive: true, force: true });
  }
}
