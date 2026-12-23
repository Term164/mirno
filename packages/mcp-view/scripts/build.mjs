// Builds the view and folds it into one HTML file for the MCP server to embed.
//
//   node scripts/build.mjs           write apps/mcp/assets/result.html
//   node scripts/build.mjs --check   build in memory and fail if the committed file differs
//
// The file is committed so `cargo build` works without Node. CI runs the check.

import { createHash } from "node:crypto";
import { mkdtemp, readFile, readdir, rm, writeFile, mkdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { build } from "vite";

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const output = path.resolve(root, "../../apps/mcp/assets/result.html");
const check = process.argv.includes("--check");

const outDir = await mkdtemp(path.join(tmpdir(), "mirno-view-"));
try {
  await build({
    root,
    logLevel: "warn",
    build: { outDir, emptyOutDir: true },
  });

  const files = await readdir(path.join(outDir, "assets"));
  const js = files.filter((f) => f.endsWith(".js"));
  const css = files.filter((f) => f.endsWith(".css"));
  const others = files.filter((f) => !f.endsWith(".js") && !f.endsWith(".css"));
  if (js.length !== 1 || css.length > 1 || others.length > 0) {
    throw new Error(`Expected one script and at most one stylesheet, found: ${files.join(", ")}`);
  }

  let html = await readFile(path.join(outDir, "index.html"), "utf8");
  const script = await readFile(path.join(outDir, "assets", js[0]), "utf8");
  const style = css.length === 1 ? await readFile(path.join(outDir, "assets", css[0]), "utf8") : "";

  // A closing tag inside inlined code would end the element early.
  if (/<\/script/i.test(script) || /<\/style/i.test(style)) {
    throw new Error("Inlined code contains a closing tag.");
  }
  // `$` patterns in a replacement string are special; use functions.
  html = html.replace(/\s*<script type="module"[^>]*><\/script>/, () => "");
  html = html.replace(/\s*<link rel="stylesheet"[^>]*>/, () => "");
  html = html.replace("</head>", () => `    <style>${style}</style>\n  </head>`);
  html = html.replace("</body>", () => `    <script type="module">${script}</script>\n  </body>`);

  if (/(src|href)=["']https?:/i.test(html) || /https?:\/\/[^"'\s)]+\.(js|css|woff2?)/i.test(html)) {
    throw new Error("The built file refers to a remote resource.");
  }
  if (/\beval\s*\(|new Function\s*\(/.test(script)) {
    throw new Error("The built file uses dynamic code evaluation.");
  }

  if (check) {
    let committed = "";
    try {
      committed = await readFile(output, "utf8");
    } catch {
      // Missing counts as stale.
    }
    if (committed !== html) {
      const hash = (text) => createHash("sha256").update(text).digest("hex").slice(0, 12);
      console.error(
        `apps/mcp/assets/result.html is stale (committed ${hash(committed)}, built ${hash(html)}). Run: pnpm --filter @mirno/mcp-view build`,
      );
      process.exitCode = 1;
    } else {
      console.log(`apps/mcp/assets/result.html is up to date (${html.length} bytes).`);
    }
  } else {
    await mkdir(path.dirname(output), { recursive: true });
    await writeFile(output, html);
    console.log(`Wrote ${path.relative(process.cwd(), output)} (${html.length} bytes).`);
  }
} finally {
  await rm(outDir, { recursive: true, force: true });
}
