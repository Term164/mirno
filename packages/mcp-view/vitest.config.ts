import { svelte } from "@sveltejs/vite-plugin-svelte";
import { defineConfig } from "vitest/config";

export default defineConfig({
  // The session class uses runes, so its file goes through the Svelte compiler.
  plugins: [svelte()],
  test: { include: ["test/**/*.test.{ts,js}"], environment: "node" },
});
