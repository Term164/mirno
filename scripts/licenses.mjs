#!/usr/bin/env node
// Writes the notices of everything that others wrote and that ships inside Mirno.
//
//   pnpm licenses:generate
//   pnpm licenses:check      Fails when the tracked file is not what would be written.
//
// Both fail when something ships under a license that `config/licenses.json` does not accept, or
// without the text of its license. What ships is asked of the tools that build it: Cargo for each
// system, and Vite for each window.

import { readFileSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";
import { failAs, root } from "./lib/project.mjs";
import { notices } from "./lib/notices.mjs";
import { problemsOf } from "./lib/license-rules.mjs";
import { shippedCrates, shippedPackages } from "./lib/shipped.mjs";

const rules = JSON.parse(readFileSync(join(root, "config", "licenses.json"), "utf8"));
const output = join(root, "THIRD_PARTY_NOTICES.txt");
const fail = failAs("licenses");

const stored = (name) => readFileSync(join(root, "config", "licenses", name), "utf8");
const toolchain = /^channel = "(.+)"$/m.exec(
  readFileSync(join(root, "rust-toolchain.toml"), "utf8"),
)?.[1];

const crates = shippedCrates(rules.programs);
const packages = await shippedPackages(rules.programs);
/** The text of a file of ours, or null when it is not there. */
const source = (path) => {
  try {
    return readFileSync(join(root, path), "utf8");
  } catch {
    return null;
  }
};
const problems = problemsOf(rules, { crates, packages, toolchain, source });
if (problems.length > 0) fail(`\n  ${problems.join("\n  ")}`);

const text = notices(rules, { crates, packages, stored });
if (process.argv.includes("--check")) {
  let tracked = "";
  try {
    tracked = readFileSync(output, "utf8");
  } catch {
    // Missing counts as not current.
  }
  if (tracked !== text)
    fail(`${relative(root, output)} is not current. Run pnpm licenses:generate.`);
} else {
  writeFileSync(output, text);
}
process.stdout.write(
  `${crates.length} Rust and ${packages.length} JavaScript packages, ${Math.round(text.length / 1024)} KB of notices\n`,
);
