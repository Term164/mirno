// Takes the pictures of the README and of the website from the real app on sample data, in light and
// dark.
//
//   pnpm screenshots
//   pnpm screenshots site     Only those of the website
//
// It follows docs/demo.md with the simulated agent. The README and the website each get an app
// with a data folder of its own, which is deleted afterwards. The words it clicks are the ones people
// see, so it fails when they change.
// Set MIRNO_CHROMIUM to use a browser that is already installed. Nothing is downloaded here.

import { spawn } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { chromium } from "playwright";
import { ended, startBridge } from "../../../scripts/lib/bridge.mjs";
import { defaults, failAs, root, webOrigin } from "../../../scripts/lib/project.mjs";
import { buildTools } from "../../../scripts/lib/tools.mjs";

const readme = join(root, "docs", "images");
const site = join(root, "apps", "site");
const sitePictures = join(site, "public", "pictures");
const only = process.argv[2];
if (only !== undefined && only !== "site") failAs("screenshots")(`use site, not ${only}`);
const desktop = join(root, "apps", "desktop");
const THEMES = ["light", "dark"];
const MAIN = { width: 1440, height: 900 };
const REVIEW = {
  width: defaults.changes.window.widthPx,
  height: defaults.changes.window.heightPx,
};
/** As narrow as the picture stays readable on a phone. */
const MAIN_NARROW = { width: 620, height: 1000 };
/** The review and the receipt have less in them, so they fit the width of a phone. */
const REVIEW_NARROW = { width: 400, height: 720 };
/** As narrow as its place on the page, and high enough for the whole question. */
const ACCESS = { width: 400, height: 1000 };
/** The website shows the review without the empty room below three rows. */
const REVIEW_SHORT = { width: REVIEW.width, height: 640 };
const DENSITY = 2;
const APPROVE = { name: "Approve 3 updates once" };
const CHART = { name: "Chart", selected: true };
/** Around a part of a window, so its edge does not touch the frame of the picture. */
const ROOM_PX = 12;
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

/** Every picture of the website and its size on the page, for `apps/site/src/pictures.json`. */
const sizes = {};

/**
 * Writes a picture as WebP, in full and at half the size for a screen of normal density. The
 * browser converts it, so this needs no program of its own.
 */
async function toSite(converter, name, png) {
  const { width, height, files } = await converter.evaluate(async (data) => {
    const image = new Image();
    image.src = `data:image/png;base64,${data}`;
    await image.decode();
    const at = (scale) => {
      const canvas = document.createElement("canvas");
      canvas.width = Math.round(image.width * scale);
      canvas.height = Math.round(image.height * scale);
      const context = canvas.getContext("2d");
      context.imageSmoothingQuality = "high";
      context.drawImage(image, 0, 0, canvas.width, canvas.height);
      return canvas.toDataURL("image/webp", 0.9).split(",")[1];
    };
    return { width: image.width, height: image.height, files: [at(1), at(0.5)] };
  }, png.toString("base64"));
  for (const [i, suffix] of ["@2x", ""].entries())
    writeFileSync(join(sitePictures, `${name}${suffix}.webp`), Buffer.from(files[i], "base64"));
  sizes[name.replace(/-(light|dark)$/, "")] = { width: width / DENSITY, height: height / DENSITY };
}

/** Ends what a run started, the last first, also when it failed half way. */
const cleanup = [];

/** An app of its own on fresh sample data, open on its main window with Production for new tabs. */
async function openApp({ bridge: program }) {
  const dataDir = mkdtempSync(join(tmpdir(), "mirno-screenshots-"));
  cleanup.push(() => rmSync(dataDir, { recursive: true, force: true }));
  const port = await freePort();
  const bridge = await startBridge(program, { origin: webOrigin(port), dataDir });
  cleanup.push(() => ended(bridge.child));
  const cache = join(desktop, "node_modules", `.vite-screenshots-${port}`);
  cleanup.push(() => rmSync(cache, { recursive: true, force: true }));
  const server = spawn(
    process.execPath,
    [join(desktop, "node_modules", "vite", "bin", "vite.js")],
    {
      cwd: desktop,
      stdio: ["ignore", "ignore", "inherit"],
      env: {
        ...process.env,
        MIRNO_WEB_PORT: String(port),
        MIRNO_WEB_CACHE: cache,
        VITE_MIRNO_BRIDGE_URL: bridge.url,
        VITE_MIRNO_BRIDGE_TOKEN: bridge.token,
      },
    },
  );
  cleanup.push(() => ended(server));
  await answers(webOrigin(port), server);

  const context = await browser.newContext({ viewport: MAIN, deviceScaleFactor: DENSITY });
  context.setDefaultTimeout(STEP_TIMEOUT_MS);
  const page = await context.newPage();
  await page.goto(webOrigin(port));
  const button = (name) => page.getByRole("button", { name });
  await button(/^New tabs/).click();
  await page.getByRole("menuitem", { name: /^Production(?! dump)/ }).click();
  const ask = async (question) => {
    await page.getByRole("textbox", { name: "Message the agent" }).fill(question);
    await button("Send").click();
  };
  return {
    page,
    button,
    ask,
    converter: await context.newPage(),
    /** A change that the agent proposes, open in the review window. */
    review: async () => {
      await ask("Disable the three test accounts.");
      await button(/Disable 3 test accounts/).click();
      // Waited for together, so that a failed click still ends in the cleaning up below.
      const [review] = await Promise.all([
        page.waitForEvent("popup"),
        page.getByRole("button", { name: "Review change", exact: true }).click(),
      ]);
      await review.setViewportSize(REVIEW);
      await review.getByRole("button", APPROVE).waitFor();
      return review;
    },
  };
}

/** Where a part of a window is, with some room around it. */
async function around(part) {
  const { x, y, width, height } = await part.boundingBox();
  return {
    x: x - ROOM_PX,
    y: y - ROOM_PX,
    width: width + 2 * ROOM_PX,
    height: height + 2 * ROOM_PX,
  };
}

/** One picture for each theme, once nothing moves any more, of a window or of one part of it. */
async function shoot(page, name, keep, part) {
  for (const colorScheme of THEMES) {
    await page.emulateMedia({ colorScheme, reducedMotion: "reduce" });
    await page.evaluate(() => document.fonts.ready);
    await page.waitForTimeout(500);
    const file = `${name}-${colorScheme}`;
    await keep(file, await page.screenshot(part ? { clip: await around(part) } : {}));
    process.stdout.write(`${file}\n`);
  }
}

/** Opens the answer from its card, so that the chart stands beside the conversation. */
async function openAnswer(page) {
  const card = page.getByRole("region", { name: /^Result: / });
  await card.getByRole("button", { name: /^Open/ }).click();
}

async function forReadme({ page, button, ask, review }) {
  const keep = (file, png) => writeFileSync(join(readme, `${file}.png`), png);
  await ask("Show weekly signups by country for the last eight complete weeks.");
  await button("Allow…").click();
  await page.getByText("The current week is not complete").waitFor();
  await openAnswer(page);
  await page.getByRole("tab", CHART).waitFor();
  await shoot(page, "investigation", keep);
  await shoot(await review(), "review", keep);
}

async function forSite({ page, button, ask, converter, review: propose }) {
  const keep = (file, png) => toSite(converter, file, png);

  // The agent asks for access, and the answer is a chart.
  await ask("Which country gained the most signups last week?");
  await button("Allow…").waitFor();
  await page.setViewportSize(ACCESS);
  await shoot(page, "access", keep, page.getByRole("region", { name: "Access request" }));
  await page.setViewportSize(MAIN);
  await button("Allow…").click();
  await page.getByText("I compared 7–13 Dec 2026").waitFor();
  await openAnswer(page);
  await page.getByRole("tab", CHART).waitFor();
  await shoot(page, "gain", keep);

  // The same for a phone. The chart is drawn for the width it has when it opens.
  await page.setViewportSize(MAIN_NARROW);
  await page.getByRole("tab", { name: "Table" }).click();
  await page.getByRole("tab", { name: "Chart" }).click();
  await shoot(page, "gain-narrow", keep);
  await page.setViewportSize(MAIN);

  // A change that a person reviews and Mirno makes.
  const review = await propose();
  await review.setViewportSize(REVIEW_SHORT);
  await shoot(review, "review", keep);
  await review.setViewportSize(REVIEW_NARROW);
  await shoot(review, "review-narrow", keep);
  // The review window closes once the change is saved. The receipt is in the tab of the change.
  await review.getByRole("button", APPROVE).click();
  const receipt = page.getByRole("region", { name: /^Receipt/ });
  await receipt.waitFor();
  await shoot(page, "receipt", keep, receipt);
  await page.setViewportSize(REVIEW_NARROW);
  await shoot(page, "receipt-narrow", keep, receipt);

  const sorted = Object.fromEntries(Object.entries(sizes).sort(([a], [b]) => (a < b ? -1 : 1)));
  writeFileSync(join(site, "src", "pictures.json"), `${JSON.stringify(sorted, null, 2)}\n`);
}

let browser;
try {
  mkdirSync(readme, { recursive: true });
  mkdirSync(sitePictures, { recursive: true });
  const tools = buildTools();
  const { MIRNO_CHROMIUM } = process.env;
  browser = await chromium.launch(MIRNO_CHROMIUM ? { executablePath: MIRNO_CHROMIUM } : {});
  const runs = only === "site" ? [forSite] : [forSite, forReadme];
  const results = await Promise.allSettled(runs.map(async (run) => run(await openApp(tools))));
  for (const { reason } of results) if (reason) throw reason;
} finally {
  await browser?.close();
  for (const end of cleanup.reverse()) await end();
}
