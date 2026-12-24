// Takes the pictures of the README from the real app on sample data, in light and dark.
//
//   pnpm screenshots
//
// It follows the start of docs/demo.md with the simulated agent, in a data folder of its own that is
// deleted afterwards. The words it clicks are the ones people see, so it fails when they change.
// Set MIRNO_CHROMIUM to use a browser that is already installed. Nothing is downloaded here.

import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright";
import { ended, startBridge } from "../../../scripts/lib/bridge.mjs";
import { defaults, root, webOrigin } from "../../../scripts/lib/project.mjs";
import { buildTools } from "../../../scripts/lib/tools.mjs";

const out = join(root, "docs", "images");
const desktop = join(root, "apps", "desktop");
const THEMES = ["light", "dark"];
const MAIN = { width: 1440, height: 900 };
const REVIEW = {
  width: defaults.changes.window.widthPx,
  height: defaults.changes.window.heightPx,
};
const START_TIMEOUT_MS = 30_000;
const STEP_TIMEOUT_MS = 10_000;

/** A port that nothing listens on. */
const freePort = () =>
  new Promise((done, failed) => {
    const probe = createServer();
    probe.once("error", failed);
    probe.listen(0, "127.0.0.1", () => {
      const { port } = probe.address();
      probe.close(() => done(port));
    });
  });

/** Waits until the page answers, or fails as soon as its server has stopped. */
async function answers(url, server) {
  const end = Date.now() + START_TIMEOUT_MS;
  while (Date.now() < end && server.exitCode === null) {
    const response = await fetch(url).catch(() => null);
    if (response?.ok) return;
    await new Promise((done) => setTimeout(done, 200));
  }
  throw new Error("the page did not start. Is `pnpm dev:web` still running?");
}

/** One picture for each theme, once nothing moves any more. */
async function shoot(page, name) {
  for (const colorScheme of THEMES) {
    await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
    await page.evaluate(() => document.fonts.ready);
    await page.waitForTimeout(500);
    await page.screenshot({ path: join(out, `${name}-${colorScheme}.png`) });
    process.stdout.write(`docs/images/${name}-${colorScheme}.png\n`);
  }
}

const dataDir = mkdtempSync(join(tmpdir(), "mirno-screenshots-"));
const children = [];
let browser;
try {
  mkdirSync(out, { recursive: true });
  const port = await freePort();
  const bridge = await startBridge(buildTools().bridge, { origin: webOrigin(port), dataDir });
  children.push(bridge.child);
  const server = spawn(
    process.execPath,
    [join(desktop, "node_modules", "vite", "bin", "vite.js")],
    {
      cwd: desktop,
      stdio: ["ignore", "ignore", "inherit"],
      env: {
        ...process.env,
        MIRNO_WEB_PORT: String(port),
        VITE_MIRNO_BRIDGE_URL: bridge.url,
        VITE_MIRNO_BRIDGE_TOKEN: bridge.token,
      },
    },
  );
  children.push(server);
  await answers(webOrigin(port), server);

  const { MIRNO_CHROMIUM } = process.env;
  browser = await chromium.launch(MIRNO_CHROMIUM ? { executablePath: MIRNO_CHROMIUM } : {});
  const context = await browser.newContext({ viewport: MAIN, deviceScaleFactor: 2 });
  context.setDefaultTimeout(STEP_TIMEOUT_MS);
  const page = await context.newPage();
  await page.goto(webOrigin(port));

  const button = (name) => page.getByRole("button", { name });
  const ask = async (question) => {
    await page.getByRole("textbox", { name: "Message the agent" }).fill(question);
    await button("Send").click();
  };

  // A question to Production, answered with a chart.
  await button(/^New tabs/).click();
  await page.getByRole("menuitem", { name: /^Production(?! dump)/ }).click();
  await ask("Show weekly signups by country for the last eight complete weeks.");
  await button("Allow…").click();
  await page.getByText("The current week is not complete").waitFor();
  await page.getByRole("tab", { name: "Chart", selected: true }).waitFor();
  await shoot(page, "investigation");

  // A change that the agent proposes and a person reviews.
  await ask("Disable the three test accounts.");
  await button(/Disable 3 test accounts/).click();
  // Waited for together, so that a failed click still ends in the cleaning up below.
  const [review] = await Promise.all([
    page.waitForEvent("popup"),
    page.getByRole("button", { name: "Review change", exact: true }).click(),
  ]);
  await review.setViewportSize(REVIEW);
  await review.getByRole("button", { name: "Approve 3 updates once" }).waitFor();
  await shoot(review, "review");
} finally {
  await browser?.close();
  await Promise.all(children.map(ended));
  rmSync(dataDir, { recursive: true, force: true });
}
