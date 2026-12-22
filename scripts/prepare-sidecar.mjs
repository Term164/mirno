#!/usr/bin/env node
// Builds `mirno-mcp` and puts it where Tauri looks for programs to ship inside the app. Tauri
// wants the target in the file name and strips it again, so it ends up beside the app's program.
// Only `tauri.bundle.conf.json` asks for it, so `cargo check` works in a fresh checkout.

import { spawnSync } from "node:child_process";
import { copyFileSync, mkdirSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const PROGRAM = "mirno-mcp";

function run(command, args, capture = false) {
  const done = spawnSync(command, args, {
    cwd: root,
    encoding: "utf8",
    maxBuffer: 64 * 1024 * 1024,
    stdio: capture ? ["ignore", "pipe", "inherit"] : "inherit",
  });
  if (done.status !== 0) {
    process.stderr.write(`prepare-sidecar: ${command} ${args[0]} failed\n`);
    process.exit(1);
  }
  return done.stdout;
}

// Tauri sets these for the commands it runs before a build.
const debug = process.env.TAURI_ENV_DEBUG !== "false";
const host = run("rustc", ["--print", "host-tuple"], true).trim();
const triple = process.env.TAURI_ENV_TARGET_TRIPLE ?? host;
const crossing = triple !== host;

run("cargo", [
  "build",
  "-p",
  PROGRAM,
  ...(debug ? [] : ["--release"]),
  ...(crossing ? ["--target", triple] : []),
]);
const metadata = JSON.parse(run("cargo", ["metadata", "--format-version", "1", "--no-deps"], true));
const suffix = triple.includes("windows") ? ".exe" : "";
const built = join(
  metadata.target_directory,
  ...(crossing ? [triple] : []),
  debug ? "debug" : "release",
  PROGRAM + suffix,
);
const folder = join(root, "apps", "desktop", "src-tauri", "sidecars");
mkdirSync(folder, { recursive: true });
copyFileSync(built, join(folder, `${PROGRAM}-${triple}${suffix}`));
