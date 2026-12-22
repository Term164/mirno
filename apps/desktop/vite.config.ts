import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";
import defaults from "../../config/defaults.json" with { type: "json" };

// `pnpm dev:web --web-port <n>` passes the port on, so two checkouts can run side by side.
const webPort = Number(
  (globalThis as { process?: { env: Record<string, string | undefined> } }).process?.env[
    "MIRNO_WEB_PORT"
  ] ?? defaults.devServer.webPort,
);

export default defineConfig({
  plugins: [svelte()],
  clearScreen: false,
  server: { host: "127.0.0.1", port: webPort, strictPort: true },
  build: {
    outDir: "dist",
    emptyOutDir: true,
    target: "es2023",
    sourcemap: false,
  },
});
