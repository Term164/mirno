// Builds the site into a folder and serves it as Cloudflare will, with the headers of
// `public/_headers`. For the test and for the picture that others show when they link to the site.

import { execFile } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";
import { fileURLToPath } from "node:url";
import { promisify } from "node:util";
import { chromium } from "playwright";

export const site = fileURLToPath(new URL("..", import.meta.url));

const TYPES = {
  ".css": "text/css",
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript",
  ".png": "image/png",
  ".svg": "image/svg+xml",
  ".txt": "text/plain; charset=utf-8",
  ".webp": "image/webp",
  ".woff": "font/woff",
  ".woff2": "font/woff2",
};

/** What was built is deleted when the program ends, also when it failed or was stopped half way. */
const built = [];
process.once("exit", () => {
  for (const folder of built) rmSync(folder, { recursive: true, force: true });
});
for (const signal of ["SIGINT", "SIGTERM"]) process.once(signal, () => process.exit(1));

/** The rule for every address. The others only say how long a file is kept. */
function headersOf(folder) {
  const [rule] = readFileSync(join(folder, "_headers"), "utf8").split(/\n\n/);
  const lines = rule.split("\n");
  if (lines[0] !== "/*") throw new Error("_headers must begin with the rule for /*");
  return Object.fromEntries(lines.slice(1).map((line) => line.trim().split(/: (.*)/, 2)));
}

/**
 * Builds with the repository public or private. Vite refuses a second build of the same site, so
 * that two do not write into one folder. Here each has a folder of its own.
 */
export async function build(repository) {
  const temporary = mkdtempSync(join(tmpdir(), "mirno-site-"));
  built.push(temporary);
  const folder = join(temporary, "dist");
  const vite = join(site, "node_modules", "vite", "bin", "vite.js");
  await promisify(execFile)(
    process.execPath,
    [vite, "build", "--outDir", folder, "--bypass-lock"],
    {
      cwd: site,
      env: { ...process.env, MIRNO_SITE_REPOSITORY: repository, TMPDIR: temporary },
    },
  );
  return folder;
}

export async function serve(folder) {
  const headers = headersOf(folder);
  const server = createServer(({ url }, response) => {
    const path = normalize(decodeURIComponent(new URL(url, "http://site").pathname));
    const send = (status, file) => {
      const content = readFileSync(join(folder, file));
      response.writeHead(status, { ...headers, "Content-Type": TYPES[extname(file)] });
      response.end(content);
    };
    try {
      send(200, path === "/" ? "index.html" : path);
    } catch {
      send(404, "404.html");
    }
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  return {
    origin: `http://127.0.0.1:${server.address().port}`,
    close: () => {
      server.closeAllConnections();
      server.close();
    },
  };
}

/** Set MIRNO_CHROMIUM to use a browser that is already installed. */
export function openBrowser() {
  const { MIRNO_CHROMIUM } = process.env;
  return chromium.launch(MIRNO_CHROMIUM ? { executablePath: MIRNO_CHROMIUM } : {});
}
