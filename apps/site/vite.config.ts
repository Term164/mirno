import { fileURLToPath } from "node:url";
import { copyFileSync, mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { svelte } from "@sveltejs/vite-plugin-svelte";
import { createServer, defineConfig, type Plugin, type ViteDevServer } from "vite";
import defaults from "../../config/defaults.json" with { type: "json" };
import settings from "../../config/site.json" with { type: "json" };
import installer from "../desktop/src-tauri/tauri.bundle.conf.json" with { type: "json" };
import own from "./package.json" with { type: "json" };

const here = (path: string) => fileURLToPath(new URL(path, import.meta.url));

/**
 * What the pages know about where they are. `private`: nothing links to the repository. `public`:
 * it can be read and built. `released`: a version can be downloaded. `MIRNO_SITE_STATE` shows
 * another state without a change to the settings.
 */
const STATES = ["private", "public", "released"];
const { name, repository } = defaults.product;
const released = settings.released as string | null;
const settled = released !== null ? "released" : repository.public ? "public" : "private";
const state = process.env["MIRNO_SITE_STATE"] ?? settled;
if (!STATES.includes(state))
  throw new Error(`MIRNO_SITE_STATE is one of ${STATES.join(", ")}, not ${state}`);
const version = released ?? own.version;
/** The names that the build gives to what it makes. */
const file = (kind: string) =>
  `${repository.url}/releases/download/v${version}/${name}_${version}_${kind}`;
const site = {
  address: settings.address,
  repository: { ...repository, public: state !== "private" },
  download:
    state === "released"
      ? {
          version,
          page: `${repository.url}/releases/tag/v${version}`,
          mac: file("aarch64.dmg"),
          windows: file("x64-setup.exe"),
          macSystem: `macOS ${parseInt(installer.bundle.macOS.minimumSystemVersion, 10)} or later`,
        }
      : null,
};
const define = { __SITE__: JSON.stringify(site) };
/** The packages of the workspace are source, which Node cannot load by itself. */
const ssr = { noExternal: [/^@mirno\//] };

type Rendered = { head: string; body: string };

/** Writes each page into its file, so it can be read before a script runs and without one. */
function prerender(): Plugin {
  let own: Promise<ViteDevServer> | undefined;
  // Its own, so that a build does not disturb `pnpm dev:site` or another build.
  let cache: string | undefined;
  const renderer = () =>
    createServer({
      root: here("."),
      configFile: false,
      plugins: [svelte()],
      define,
      ssr,
      appType: "custom",
      logLevel: "error",
      cacheDir: (cache = mkdtempSync(join(tmpdir(), "mirno-site-cache-"))),
      server: { middlewareMode: true, hmr: false, ws: false, watch: null },
    });
  return {
    name: "mirno-prerender",
    transformIndexHtml: {
      order: "pre",
      async handler(html, { server }) {
        const page = /data-page="(\w+)"/.exec(html)?.[1];
        const from = server ?? (await (own ??= renderer()));
        const { render } = await from.ssrLoadModule("/src/render.ts");
        const { head, body } = render(page) as Rendered;
        return html.replace("<!--head-->", () => head).replace("<!--page-->", () => body);
      },
    },
    async closeBundle() {
      await (await own)?.close();
      if (cache) rmSync(cache, { recursive: true, force: true });
      own = cache = undefined;
    },
  };
}

/** The fonts, icons and code of others go with their licences. */
function notices(): Plugin {
  const name = "THIRD_PARTY_NOTICES.txt";
  return {
    name: "mirno-notices",
    apply: "build",
    writeBundle: ({ dir }) => copyFileSync(here(`../../${name}`), join(dir!, name)),
  };
}

export default defineConfig({
  plugins: [svelte(), prerender(), notices()],
  define,
  ssr,
  clearScreen: false,
  server: { host: "127.0.0.1", port: settings.devPort, strictPort: true, fs: { allow: ["../.."] } },
  preview: { host: "127.0.0.1", port: settings.devPort, strictPort: true },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    target: "es2023",
    // A file inside a stylesheet as data would need a looser content policy.
    assetsInlineLimit: 0,
    rolldownOptions: { input: { home: here("index.html"), missing: here("404.html") } },
  },
});
