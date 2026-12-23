import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig, type Plugin } from "vite";
import defaults from "../../config/defaults.json" with { type: "json" };

// `pnpm dev:web --web-port <n>` passes the port on, so two checkouts can run side by side.
const webPort = Number(
  (globalThis as { process?: { env: Record<string, string | undefined> } }).process?.env[
    "MIRNO_WEB_PORT"
  ] ?? defaults.devServer.webPort,
);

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

export default defineConfig({
  plugins: [svelte(), withoutBridge],
  clearScreen: false,
  server: { host: "127.0.0.1", port: webPort, strictPort: true },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    target: "es2023",
    sourcemap: false,
  },
});
