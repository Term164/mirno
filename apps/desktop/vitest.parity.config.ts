import { defineConfig } from "vitest/config";

// Runs only through `pnpm test:parity`, which starts the development bridge first.
export default defineConfig({
  test: {
    name: "parity",
    environment: "node",
    include: ["src/**/*.parity.ts"],
    testTimeout: 30_000,
  },
});
