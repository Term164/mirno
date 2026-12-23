// Where things are, and what `config/defaults.json` says. Used by the scripts and by the tests that
// run outside a browser.

import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

export const root = resolve(dirname(fileURLToPath(import.meta.url)), "../..");
export const defaults = JSON.parse(readFileSync(join(root, "config", "defaults.json"), "utf8"));

/** The page that the bridge accepts. It refuses every other origin. */
export const webOrigin = (port = defaults.devServer.webPort) => `http://127.0.0.1:${port}`;

/** What describes the servers that `pnpm servers up` started. */
export const serverFiles = join(root, ".mirno", "servers");
export const serversFile = join(serverFiles, "servers.json");

/** Ends a script with a message that names it. */
export const failAs = (script) => (message) => {
  process.stderr.write(`${script}: ${message}\n`);
  process.exit(1);
};
