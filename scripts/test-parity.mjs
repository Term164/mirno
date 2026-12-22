#!/usr/bin/env node
// Sends the same requests to the in-memory service and to the real service behind the
// development bridge, and compares what comes back by shape and error code.
//
//   pnpm test:parity
//
// Builds the bridge if it is out of date, starts it on a free port with a throwaway data
// directory and a token made for this run, runs the comparison, then stops the bridge and
// removes the directory. Nothing else is started and nothing outside the temp directory is written.

import { spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { createInterface } from "node:readline";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const LISTENING = "MIRNO_BRIDGE_LISTENING ";
// The bridge only accepts this exact origin. The comparison sends the same one.
const ORIGIN = "http://127.0.0.1:5177";

function fail(message) {
  process.stderr.write(`test:parity: ${message}\n`);
  process.exit(1);
}

const build = spawnSync("cargo", ["build", "-p", "mirno-bridge"], { cwd: root, stdio: "inherit" });
if (build.status !== 0) fail("the bridge did not build");
const metadata = spawnSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], {
  cwd: root,
  encoding: "utf8",
  maxBuffer: 64 * 1024 * 1024,
});
if (metadata.status !== 0) fail("cargo metadata failed");
const binary = join(
  JSON.parse(metadata.stdout).target_directory,
  "debug",
  process.platform === "win32" ? "mirno-bridge.exe" : "mirno-bridge",
);
if (!existsSync(binary)) fail(`missing ${binary}`);

const dataDir = mkdtempSync(join(tmpdir(), "mirno-parity-"));
const token = randomBytes(32).toString("hex");
let bridge = null;
let finished = false;

function cleanup() {
  if (bridge && bridge.exitCode === null) bridge.kill();
  rmSync(dataDir, { recursive: true, force: true });
}

function finish(code) {
  if (finished) return;
  finished = true;
  cleanup();
  process.exit(code);
}

for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) process.on(signal, () => finish(130));

bridge = spawn(binary, ["--origin", ORIGIN, "--data-dir", dataDir, "--port", "0"], {
  cwd: root,
  env: { ...process.env, MIRNO_BRIDGE_TOKEN: token },
  stdio: ["ignore", "inherit", "pipe"],
});
bridge.on("error", (error) => {
  process.stderr.write(`test:parity: could not start the bridge: ${error.message}\n`);
  finish(1);
});
bridge.on("exit", (code) => {
  if (!finished) {
    process.stderr.write(`test:parity: the bridge stopped early (code ${code ?? "none"})\n`);
    finish(1);
  }
});

let started = false;
createInterface({ input: bridge.stderr }).on("line", (line) => {
  if (!line.startsWith(LISTENING)) {
    process.stderr.write(`${line}\n`);
    return;
  }
  if (started) return;
  started = true;
  const { port } = JSON.parse(line.slice(LISTENING.length));
  const runner = spawn(
    process.execPath,
    [
      join(root, "apps", "desktop", "node_modules", "vitest", "vitest.mjs"),
      "run",
      "--config",
      "vitest.parity.config.ts",
    ],
    {
      cwd: join(root, "apps", "desktop"),
      stdio: "inherit",
      env: {
        ...process.env,
        MIRNO_PARITY_URL: `ws://127.0.0.1:${port}/ws`,
        MIRNO_PARITY_TOKEN: token,
        MIRNO_PARITY_ORIGIN: ORIGIN,
      },
    },
  );
  runner.on("error", (error) => {
    process.stderr.write(`test:parity: could not run vitest: ${error.message}\n`);
    finish(1);
  });
  runner.on("exit", (code) => finish(code ?? 1));
});
