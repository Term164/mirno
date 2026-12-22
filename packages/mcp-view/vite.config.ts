import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";
import defaults from "../../config/defaults.json" with { type: "json" };

/**
 * One JavaScript chunk and one stylesheet, no dynamic imports and no assets on disk.
 * `scripts/build.mjs` folds both into the HTML file.
 */
export default defineConfig({
  plugins: [svelte()],
  define: { AGENT_SUMMARY_ROWS: JSON.stringify(defaults.limits.agentSummaryRows) },
  build: {
    target: "es2022",
    cssCodeSplit: false,
    assetsInlineLimit: Number.MAX_SAFE_INTEGER,
    modulePreload: false,
    reportCompressedSize: false,
    chunkSizeWarningLimit: 600,
    rolldownOptions: {
      output: { codeSplitting: false },
    },
  },
});
