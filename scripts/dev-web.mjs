#!/usr/bin/env node
// Starts the development bridge and the Vite dev server together, and stops both on exit.
//
//   pnpm dev:web [--port <n>] [--web-port <n>] [--fresh] [--engine sqlite|postgres|mysql]
//                [--live-agents] [--program-file <path>]
//
// --port     Port for the bridge. Default: any free port.
// --web-port Port for the Vite page. Default: devServer.webPort in config/defaults.json.
// --fresh    Delete the bridge's synthetic data first so it is rebuilt from the fixtures.
// --live-agents  Also offer the agents installed here, Claude Code and Codex. They send what you
//            allow to their own service, so this is off unless you ask for it.
// --program-file  What the file dialog for the program of an agent answers. A browser has none.
// --engine   Where the sample databases live. Default: sqlite. The others need `pnpm servers up`.
//
// The bridge token is made here for each run and handed to both programs through their
// environment. It never appears in a URL, an argument or a log line.

import { spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, readFileSync, rmSync } from "node:fs";
import { createInterface } from "node:readline";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const desktop = join(root, "apps", "desktop");
const defaults = JSON.parse(readFileSync(join(root, "config", "defaults.json"), "utf8"));
const SERVERS = join(root, ".mirno", "servers", "servers.json");
const ENGINES = ["sqlite", "postgres", "mysql"];
const LISTENING = "MIRNO_BRIDGE_LISTENING ";

function fail(message) {
  process.stderr.write(`dev:web: ${message}\n`);
  process.exit(1);
}

function parseArgs(argv) {
  const options = {
    port: 0,
    webPort: defaults.devServer.webPort,
    fresh: false,
    engine: "sqlite",
    live: false,
    program: null,
  };
  for (let i = 0; i < argv.length; i += 1) {
    const [name, inline] = argv[i].split("=", 2);
    if (name === "--fresh") options.fresh = true;
    else if (name === "--live-agents") options.live = true;
    else if (name === "--program-file") options.program = inline ?? argv[(i += 1)];
    else if (name === "--port" || name === "--web-port") {
      const value = inline ?? argv[(i += 1)];
      const port = Number(value);
      const lowest = name === "--port" ? 0 : 1;
      if (!Number.isInteger(port) || port < lowest || port > 65535)
        fail(`${name} must be ${lowest} to 65535`);
      if (name === "--port") options.port = port;
      else options.webPort = port;
    } else if (name === "--engine") {
      options.engine = inline ?? argv[(i += 1)];
      if (!ENGINES.includes(options.engine)) fail(`--engine must be ${ENGINES.join(", ")}`);
    } else fail(`unknown argument ${argv[i]}`);
  }
  return options;
}

const options = parseArgs(process.argv.slice(2));
// Vite runs on this host and port with a strict port (see apps/desktop/vite.config.ts).
const DEV_ORIGIN = `http://127.0.0.1:${options.webPort}`;
// Each engine keeps its own app data, because the same connection names point at other databases.
const DATA_DIR = join(
  root,
  ".mirno",
  options.engine === "sqlite" ? "dev" : `dev-${options.engine}`,
);
if (options.engine !== "sqlite" && !existsSync(SERVERS)) fail("run `pnpm servers up` first");
if (options.fresh) rmSync(DATA_DIR, { recursive: true, force: true });

const children = [];
let stopping = false;

function stop(code) {
  if (stopping) return;
  stopping = true;
  for (const child of children) if (child.exitCode === null) child.kill();
  // Give them a moment, then leave.
  setTimeout(() => process.exit(code), 1500).unref();
  if (children.every((c) => c.exitCode !== null)) process.exit(code);
}

for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(signal, () => stop(0));

function run(command, args, extra = {}) {
  const child = spawn(command, args, { cwd: root, ...extra });
  children.push(child);
  child.on("exit", (code) => {
    if (!stopping)
      process.stderr.write(`dev:web: ${command} stopped${code ? ` (code ${code})` : ""}\n`);
    stop(code ?? 0);
  });
  child.on("error", (error) => fail(`could not start ${command}: ${error.message}`));
  return child;
}

// Build first, with its output shown, then run the binary directly so stopping it is reliable.
const build = spawnSync("cargo", ["build", "-p", "mirno-bridge", "-p", "mirno-mcp"], {
  cwd: root,
  stdio: "inherit",
});
if (build.status !== 0) fail("the bridge did not build");
const metadata = spawnSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], {
  cwd: root,
  encoding: "utf8",
  maxBuffer: 64 * 1024 * 1024,
});
if (metadata.status !== 0) fail("cargo metadata failed");
const targetDir = JSON.parse(metadata.stdout).target_directory;
const binary = join(
  targetDir,
  "debug",
  process.platform === "win32" ? "mirno-bridge.exe" : "mirno-bridge",
);
if (!existsSync(binary)) fail(`missing ${binary}`);

const token = randomBytes(32).toString("hex");
const bridge = run(
  binary,
  [
    "--origin",
    DEV_ORIGIN,
    "--data-dir",
    DATA_DIR,
    "--port",
    String(options.port),
    "--engine",
    options.engine,
    ...(options.live ? ["--live-agents"] : []),
    ...(options.program ? ["--program-file", options.program] : []),
  ],
  {
    env: { ...process.env, MIRNO_BRIDGE_TOKEN: token, MIRNO_SERVERS: SERVERS },
    stdio: ["ignore", "inherit", "pipe"],
  },
);

let vite = null;
createInterface({ input: bridge.stderr }).on("line", (line) => {
  if (!line.startsWith(LISTENING)) {
    process.stderr.write(`${line}\n`);
    return;
  }
  if (vite) return;
  const { port } = JSON.parse(line.slice(LISTENING.length));
  const viteBin = join(desktop, "node_modules", "vite", "bin", "vite.js");
  if (!existsSync(viteBin)) fail("vite is not installed. Run `pnpm install`.");
  process.stderr.write(`dev:web: bridge on 127.0.0.1:${port}\n`);
  vite = run(process.execPath, [viteBin], {
    cwd: desktop,
    stdio: "inherit",
    env: {
      ...process.env,
      MIRNO_WEB_PORT: String(options.webPort),
      VITE_MIRNO_BRIDGE_URL: `ws://127.0.0.1:${port}/ws`,
      VITE_MIRNO_BRIDGE_TOKEN: token,
    },
  });
});
