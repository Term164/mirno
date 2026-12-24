import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig, type Plugin } from "vite";
import defaults from "../../config/defaults.json" with { type: "json" };

const { env } = (globalThis as unknown as { process: { env: Record<string, string | undefined> } })
  .process;

// `pnpm dev:web --web-port <n>` passes the port on, so two checkouts can run side by side.
const webPort = Number(env["MIRNO_WEB_PORT"] ?? defaults.devServer.webPort);

// Two servers of one checkout cannot share what Vite prepares, so a script gives each its own place.
const cacheDir = env["MIRNO_WEB_CACHE"];

/** Stops a build that would ship the transport of the development bridge. */
const withoutBridge: Plugin = {
  name: "mirno-without-bridge",
  apply: "build",
  generateBundle(_options, bundle) {
    for (const file of Object.values(bundle)) {
      const bridge =
        file.type === "chunk" &&
        file.moduleIds.find((id) => /\/transport\/(setup-)?bridge\.ts$/.test(id));
      if (bridge) this.error(`${bridge} is for development only and must not be in a build.`);
    }
  },
};

/**
 * Stops a build whose windows load the chart library at the start. It is larger than the rest of
 * the main window, and one static import anywhere would bring it back unnoticed.
 */
const chartsOnDemand: Plugin = {
  name: "mirno-charts-on-demand",
  apply: "build",
  generateBundle(_options, bundle) {
    const chunks = Object.values(bundle).filter((file) => file.type === "chunk");
    const library = chunks.filter((file) => file.moduleIds.some((id) => id.includes("/echarts/")));
    for (const chunk of library) {
      const loader = chunks.find((file) => file.imports.includes(chunk.fileName));
      if (chunk.isEntry || !chunk.isDynamicEntry || loader) {
        this.error("The chart library must only be loaded by import() in ResultChart.svelte.");
      }
    }
  },
};

export default defineConfig({
  plugins: [svelte(), withoutBridge, chartsOnDemand],
  clearScreen: false,
  ...(cacheDir ? { cacheDir } : {}),
  server: { host: "127.0.0.1", port: webPort, strictPort: true },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    target: "es2023",
    sourcemap: false,
  },
});
