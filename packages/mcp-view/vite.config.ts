import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vite";

/**
 * One JavaScript chunk and one stylesheet, no dynamic imports and no assets on disk.
 * `scripts/build.mjs` folds both into the HTML file.
 */
export default defineConfig({
  plugins: [svelte()],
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
