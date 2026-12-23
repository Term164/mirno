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

import { spawn } from "node:child_process";
import { existsSync, rmSync } from "node:fs";
import { join } from "node:path";
import { parseArgs } from "node:util";
import { ended, startBridge } from "./lib/bridge.mjs";
import { defaults, failAs, root, serversFile, webOrigin } from "./lib/project.mjs";
import { buildTools } from "./lib/tools.mjs";

const fail = failAs("dev:web");
const ENGINES = ["sqlite", "postgres", "mysql"];

function readOptions() {
  try {
    return parseArgs({
      options: {
        port: { type: "string", default: "0" },
        "web-port": { type: "string", default: String(defaults.devServer.webPort) },
        fresh: { type: "boolean", default: false },
        "live-agents": { type: "boolean", default: false },
        "program-file": { type: "string" },
        engine: { type: "string", default: ENGINES[0] },
      },
    }).values;
  } catch (error) {
    return fail(error.message);
  }
}

function portOf(name, lowest) {
  const port = Number(options[name]);
  if (!Number.isInteger(port) || port < lowest || port > 65535)
    fail(`--${name} must be ${lowest} to 65535`);
  return port;
}

const options = readOptions();
const bridgePort = portOf("port", 0);
const webPort = portOf("web-port", 1);
const { engine } = options;
if (!ENGINES.includes(engine)) fail(`--engine must be ${ENGINES.join(", ")}`);
if (engine !== "sqlite" && !existsSync(serversFile)) fail("run `pnpm servers up` first");
const desktop = join(root, "apps", "desktop");
const vite = join(desktop, "node_modules", "vite", "bin", "vite.js");
if (!existsSync(vite)) fail("vite is not installed. Run `pnpm install`.");
// Each engine keeps its own app data, because the same connection names point at other databases.
const dataDir = join(root, ".mirno", engine === "sqlite" ? "dev" : `dev-${engine}`);
if (options.fresh) rmSync(dataDir, { recursive: true, force: true });

const children = [];
let stopping = false;

/** Stops both programs and leaves, at the latest after a moment. */
async function stop(code) {
  if (stopping) return;
  stopping = true;
  setTimeout(() => process.exit(code), 1500).unref();
  await Promise.all(children.map(ended));
  process.exit(code);
}

function watch(name, child) {
  children.push(child);
  child.once("exit", (code) => {
    if (!stopping) process.stderr.write(`dev:web: ${name} stopped (code ${code ?? "none"})\n`);
    stop(code ?? 0);
  });
}

for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(signal, () => stop(0));

try {
  const bridge = await startBridge(buildTools().bridge, {
    origin: webOrigin(webPort),
    dataDir,
    port: bridgePort,
    args: [
      ...["--engine", engine],
      ...(options["live-agents"] ? ["--live-agents"] : []),
      ...(options["program-file"] ? ["--program-file", options["program-file"]] : []),
    ],
    env: { MIRNO_SERVERS: serversFile },
    onLog: (line) => process.stderr.write(`${line}\n`),
  });
  watch("the bridge", bridge.child);
  process.stderr.write(`dev:web: bridge on ${bridge.url}\n`);
  const page = spawn(process.execPath, [vite], {
    cwd: desktop,
    stdio: "inherit",
    env: {
      ...process.env,
      MIRNO_WEB_PORT: String(webPort),
      VITE_MIRNO_BRIDGE_URL: bridge.url,
      VITE_MIRNO_BRIDGE_TOKEN: bridge.token,
    },
  });
  page.once("error", (error) => fail(`could not start vite: ${error.message}`));
  watch("vite", page);
} catch (error) {
  fail(error.message);
}
