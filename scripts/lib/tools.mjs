// Builds the programs that scripts and tests start.

import { execFileSync } from "node:child_process";
import { join, resolve } from "node:path";
import { root } from "./project.mjs";

/**
 * A folder of their own. Any other cargo command replaces the programs in `target/debug`, also
 * while a test runs them.
 */
const folder = join(resolve(root, process.env.CARGO_TARGET_DIR ?? "target"), "tools");
const suffix = process.platform === "win32" ? ".exe" : "";

/** Builds the bridge and the tool server, which have to lie side by side. */
export function buildTools() {
  const packages = ["-p", "mirno-bridge", "-p", "mirno-mcp"];
  execFileSync("cargo", ["build", "--quiet", "--target-dir", folder, ...packages], {
    cwd: root,
    stdio: "inherit",
  });
  const program = (name) => join(folder, "debug", name + suffix);
  return { bridge: program("mirno-bridge"), mcp: program("mirno-mcp") };
}
