#!/usr/bin/env node
// Writes the TypeScript and JSON Schema of the Rust contracts into `packages/contracts`.
//
//   pnpm contracts:generate
//
// The types are written by the tests of `mirno-contracts`. A plain `cargo test` writes them below
// `target`, so running the tests never changes a tracked file. This script points them at a
// folder of its own first and replaces the tracked ones only when every test has passed, which
// also removes the file of a type that is gone.

import { spawnSync } from "node:child_process";
import { cpSync, mkdtempSync, readdirSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const contracts = join(root, "packages", "contracts");
const written = mkdtempSync(join(tmpdir(), "mirno-contracts-"));
const outputs = [
  {
    variable: "TS_RS_EXPORT_DIR",
    from: join(written, "types"),
    to: join(contracts, "src", "generated"),
  },
  { variable: "MIRNO_SCHEMA_DIR", from: join(written, "schemas"), to: join(contracts, "schemas") },
];

function run(command, args, env = {}) {
  const done = spawnSync(command, args, {
    cwd: root,
    stdio: "inherit",
    env: { ...process.env, ...env },
  });
  if (done.error) throw done.error;
  if (done.status !== 0) throw new Error(`${command} ${args.join(" ")} failed`);
}

try {
  run(
    "cargo",
    ["test", "-p", "mirno-contracts", "--quiet"],
    Object.fromEntries(outputs.map(({ variable, from }) => [variable, from])),
  );
  for (const { variable, from } of outputs) {
    if (readdirSync(from).length === 0) throw new Error(`${variable}: nothing was written`);
  }
  for (const { from, to } of outputs) {
    rmSync(to, { recursive: true, force: true });
    cpSync(from, to, { recursive: true });
  }
  run(process.execPath, [
    join(root, "node_modules", "prettier", "bin", "prettier.cjs"),
    "--write",
    outputs[0].to,
    "--log-level",
    "warn",
  ]);
} catch (error) {
  process.stderr.write(`contracts:generate: ${error.message}\n`);
  process.exitCode = 1;
} finally {
  rmSync(written, { recursive: true, force: true });
}
