// Builds the programs that scripts and tests start.

import { execFileSync } from "node:child_process";
import { mkdirSync } from "node:fs";
import { join, resolve } from "node:path";
import { root } from "./project.mjs";

/**
 * A folder of their own. Any other cargo command replaces the programs in `target/debug`, also
 * while a test runs them.
 */
const folder = join(resolve(root, process.env.CARGO_TARGET_DIR ?? "target"), "tools");
const onWindows = process.platform === "win32";

/** The file of a program, as this system wants it named. */
export const fileOf = (program) => (onWindows ? `${program}.exe` : program);

/** Builds the bridge and the tool server, which have to lie side by side. */
export function buildTools() {
  const packages = ["-p", "mirno-bridge", "-p", "mirno-mcp"];
  execFileSync("cargo", ["build", "--quiet", "--target-dir", folder, ...packages], {
    cwd: root,
    stdio: "inherit",
  });
  const program = (name) => join(folder, "debug", fileOf(name));
  return { bridge: program("mirno-bridge"), mcp: program("mirno-mcp") };
}

/** Builds a program of one file, which gets `env` while it is compiled. */
export function buildFile(source, name, env) {
  mkdirSync(folder, { recursive: true });
  const program = join(folder, fileOf(name));
  execFileSync("rustc", ["--edition", "2024", "-o", program, source], {
    cwd: root,
    stdio: "inherit",
    env: { ...process.env, ...env },
  });
  return program;
}
