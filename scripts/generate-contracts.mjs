#!/usr/bin/env node
// Writes the TypeScript and JSON Schema of the Rust contracts into `packages/contracts`.
//
//   pnpm contracts:generate
//   pnpm contracts:check      Fails when the tracked files are not what would be written.
//
// The types are written by the tests of `mirno-contracts`. A plain `cargo test` writes them below
// `target`, so running the tests never changes a tracked file. This script points them at a
// folder of its own first and replaces the tracked ones only when every test has passed, which
// also removes the file of a type that is gone.

import { spawnSync } from "node:child_process";
import { cpSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, relative } from "node:path";
import { isDeepStrictEqual } from "node:util";
import { root } from "./lib/project.mjs";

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

/** The files of a folder with what is in them. */
function contents(folder) {
  const names = readdirSync(folder, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => relative(folder, join(entry.parentPath, entry.name)))
    .sort();
  return names.map((name) => [name, readFileSync(join(folder, name), "utf8")]);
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
  // The list of all types, so that nobody has to add a new one by hand.
  const types = outputs[0].from;
  const names = readdirSync(types)
    .map((file) => file.replace(/\.ts$/, ""))
    .sort();
  writeFileSync(
    join(types, "index.ts"),
    names.map((name) => `export type { ${name} } from "./${name}";\n`).join(""),
  );
  run(process.execPath, [
    join(root, "node_modules", "prettier", "bin", "prettier.cjs"),
    ...["--write", types],
    ...["--config", join(root, ".prettierrc.json")],
    ...["--log-level", "warn"],
  ]);
  for (const { from, to } of outputs) {
    if (process.argv.includes("--check")) {
      if (!isDeepStrictEqual(contents(from), contents(to)))
        throw new Error(`${relative(root, to)} is not current. Run pnpm contracts:generate.`);
    } else {
      rmSync(to, { recursive: true, force: true });
      cpSync(from, to, { recursive: true });
    }
  }
} catch (error) {
  process.stderr.write(`contracts:generate: ${error.message}\n`);
  process.exitCode = 1;
} finally {
  rmSync(written, { recursive: true, force: true });
}
