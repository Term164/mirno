import { svelte } from "@sveltejs/vite-plugin-svelte";
import { playwright } from "@vitest/browser-playwright";
import { defineConfig } from "vitest/config";

// Set MIRNO_CHROMIUM to use a Chromium that is already installed instead of Playwright's own download.
const executablePath = (globalThis as { process?: { env: Record<string, string | undefined> } })
  .process?.env["MIRNO_CHROMIUM"];

export default defineConfig({
  plugins: [svelte()],
  resolve: { conditions: ["browser"] },
  // Looks for the packages that are used at each start. Vite keeps its list from an earlier run
  // otherwise, and a package that is new since then reloads the page in the middle of a test.
  optimizeDeps: { force: true },
  test: {
    projects: [
      {
        extends: true,
        test: {
          name: "unit",
          environment: "node",
          include: ["src/**/*.test.ts"],
          exclude: ["src/**/*.browser.test.ts"],
        },
      },
      {
        extends: true,
        test: {
          name: "browser",
          include: ["src/**/*.browser.test.ts"],
          browser: {
            enabled: true,
            headless: true,
            provider: playwright(executablePath ? { launchOptions: { executablePath } } : {}),
            instances: [{ browser: "chromium" }],
          },
        },
      },
    ],
  },
});
