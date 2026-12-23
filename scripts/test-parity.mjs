#!/usr/bin/env node
// Sends the same requests to the in-memory service and to the real service behind the
// development bridge, and compares what comes back by shape and error code.
//
//   pnpm test:parity
//
// The bridge gets a throwaway data folder. Nothing outside it is written.

import { spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ended, startBridge } from "./lib/bridge.mjs";
import { failAs, root, webOrigin } from "./lib/project.mjs";
import { buildTools } from "./lib/tools.mjs";

const desktop = join(root, "apps", "desktop");
const dataDir = mkdtempSync(join(tmpdir(), "mirno-parity-"));
const children = [];

async function clean() {
  await Promise.all(children.map(ended));
  rmSync(dataDir, { recursive: true, force: true });
}

for (const signal of ["SIGINT", "SIGTERM", "SIGHUP"]) {
  process.on(signal, () => clean().then(() => process.exit(130)));
}

try {
  const origin = webOrigin();
  const bridge = await startBridge(buildTools().bridge, {
    origin,
    dataDir,
    onLog: (line) => process.stderr.write(`${line}\n`),
  });
  children.push(bridge.child);
  const vitest = join(desktop, "node_modules", "vitest", "vitest.mjs");
  const comparison = spawn(
    process.execPath,
    [vitest, "run", "--config", "vitest.parity.config.ts"],
    {
      cwd: desktop,
      stdio: "inherit",
      env: {
        ...process.env,
        MIRNO_PARITY_URL: bridge.url,
        MIRNO_PARITY_TOKEN: bridge.token,
        MIRNO_PARITY_ORIGIN: origin,
      },
    },
  );
  children.push(comparison);
  process.exitCode = await new Promise((done, failed) => {
    comparison.once("error", failed);
    comparison.once("exit", (code) => done(code ?? 1));
    // Without the service every comparison would wait until it is given up.
    bridge.child.once("exit", () => failed(new Error("the bridge stopped early")));
  });
  await clean();
} catch (error) {
  await clean();
  failAs("test:parity")(error.message);
}
