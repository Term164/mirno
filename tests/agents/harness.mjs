// Runs the real service behind the development bridge, and talks to it the way the app does.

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
import { delimiter, join } from "node:path";
import { ended, startBridge } from "../../scripts/lib/bridge.mjs";
import { defaults, webOrigin } from "../../scripts/lib/project.mjs";
import { buildFile, fileOf } from "../../scripts/lib/tools.mjs";

const WAIT_MS = 180_000;

/** Every agent that is a program on this computer. */
export const agents = Object.values(defaults.agents).filter((agent) => agent?.program);

const onWindows = process.platform === "win32";
let launcher;

/** Puts a script in the place of a program. */
export function place(source, program) {
  if (!onWindows) {
    copyFileSync(source, program);
    chmodSync(program, 0o755);
    return;
  }
  launcher ??= buildFile(join(import.meta.dirname, "launcher.rs"), `launcher-${process.pid}`, {
    MIRNO_TEST_NODE: process.execPath,
  });
  copyFileSync(launcher, fileOf(program));
  copyFileSync(source, `${program}.mjs`);
}

process.once("exit", () => launcher && rmSync(launcher, { force: true }));

/** Puts one of the scripts beside this file in the place of a program. */
export const script = (file, program) => (bin) =>
  place(join(import.meta.dirname, file), join(bin, program));

/** Lets the program that is installed here be found. */
export const real = (program) => (bin) => rmSync(join(bin, fileOf(program)));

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
  static async start(program, install, picks = null) {
    const app = new App(mkdtempSync(join(tmpdir(), "mirno-agents-")));
    mkdirSync(app.bin);
    for (const agent of agents) {
      place(join(import.meta.dirname, "no-agent.mjs"), join(app.bin, agent.program));
    }
    await install?.(app.bin);
    // A file without an extension is read as CommonJS unless the folder says otherwise.
    writeFileSync(join(app.bin, "package.json"), '{ "type": "module" }');
    await app.#open(program, picks ? ["--program-file", join(app.bin, picks)] : []);
    return app;
  }

  /** Opens the service again on the data of one that has quit. */
  async reopen(program) {
    const app = new App(this.#home);
    await app.#open(program);
    return app;
  }

  async #open(program, more = []) {
    const origin = webOrigin();
    const { child, token, url } = await startBridge(program, {
      origin,
      dataDir: join(this.#home, "data"),
      args: ["--live-agents", ...more],
      env: { PATH: `${this.bin}${delimiter}${process.env.PATH}` },
      onLog: (line) => process.env.MIRNO_TEST_LOG && process.stderr.write(`${line}\n`),
    });
    this.#bridge = child;
    await this.#connect(url, token, origin);
  }

  #connect(url, token, origin) {
    this.#socket = new WebSocket(url, { headers: { Origin: origin } });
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

  /** The process of the service. */
  get pid() {
    return this.#bridge.pid;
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

  /** Ends the service the way a normal quit does. On Windows it is a crash, where nothing can be cleaned up. */
  async quit() {
    this.#socket?.close();
    await ended(this.#bridge);
  }

  async stop() {
    await this.quit();
    // Windows lets go of the files of a program a moment after its end.
    rmSync(this.#home, { recursive: true, force: true, maxRetries: 10 });
  }
}
