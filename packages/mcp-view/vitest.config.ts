import { defineConfig } from "vitest/config";

// The tests read labels only. The package index ships Svelte components, so the tests resolve it
// to the plain module the labels live in.
export default defineConfig({
  resolve: {
    alias: { "@mirno/views": new URL("../views/src/format/target.ts", import.meta.url).pathname },
  },
  test: { include: ["test/**/*.test.ts"], environment: "node" },
});
