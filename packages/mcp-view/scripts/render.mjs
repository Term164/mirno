// Renders the built view in a real browser through the minimal host page, checks it, and writes
// screenshots at 320 px and 720 px in light and dark.
//
//   node scripts/render.mjs [--out <dir>]
//
// Data comes from the real `mirno-mcp --demo` binary, so this exercises the whole path:
// resources/read for the HTML, tools/call for the result, the host page for the protocol.
// Set MIRNO_CHROMIUM to use a browser that is already installed. Nothing is downloaded here.

import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";
import { chromium } from "playwright";
import { McpProcess, UI_URI, binaryPath } from "../../../tests/mcp/harness.mjs";

const here = path.dirname(fileURLToPath(import.meta.url));
const hostPage = pathToFileURL(path.resolve(here, "../../../tests/mcp/host/host.html")).href;
const outArg = process.argv.indexOf("--out");
const outDir = path.resolve(outArg > 0 ? (process.argv[outArg + 1] ?? ".") : "render-output");
await mkdir(outDir, { recursive: true });

// ---- get the HTML and the results from the server ----------------------------------------------

const server = new McpProcess(binaryPath(), ["--demo"]);
await server.initialize({ ui: true });
const html = (await server.request("resources/read", { uri: UI_URI })).result.contents[0].text;
const handles = ["sample_signup_change", "sample_weekly_signups", "sample_accounts"];
const results = {};
for (const resultId of handles) {
  results[resultId] = (await server.callTool("show_result", { resultId })).result;
}
const tableResult = (
  await server.callTool("show_result", { resultId: "sample_signup_change", view: "table" })
).result;
const errorServer = new McpProcess(binaryPath());
await errorServer.initialize({ ui: true });
const errorResult = (await errorServer.callTool("show_result", { resultId: "x" })).result;
await Promise.all([server.close(), errorServer.close()]);

// ---- drive the browser --------------------------------------------------------------------------

// MIRNO_CHROMIUM points at an installed Chromium or Chrome when Playwright's own download is absent.
const browser = await chromium.launch(
  process.env.MIRNO_CHROMIUM ? { executablePath: process.env.MIRNO_CHROMIUM } : {},
);
const problems = [];

async function open({ width, theme, result, input, cancel = false }) {
  const context = await browser.newContext({
    viewport: { width, height: 900 },
    colorScheme: theme,
    reducedMotion: "reduce",
  });
  const page = await context.newPage();
  page.on("console", (message) => {
    if (message.type() === "error" || message.type() === "warning")
      problems.push(`${message.type()}: ${message.text()}`);
  });
  page.on("pageerror", (error) => problems.push(`pageerror: ${error.message}`));
  await page.addInitScript(
    (config) => {
      window.__HOST__ = config;
    },
    { html, result, input, theme, locale: "en-GB", cancel },
  );
  await page.goto(hostPage);
  const frame = page.frameLocator("#frame");
  return { context, page, frame };
}

async function settle(page) {
  await page.waitForFunction(() => window.hostState?.initialized === true);
  await page.waitForTimeout(350);
}

const shots = [];
for (const width of [320, 720]) {
  for (const theme of ["light", "dark"]) {
    for (const [name, result] of [
      ["change-chart", results.sample_signup_change],
      ["change-table", tableResult],
      ["weekly-line", results.sample_weekly_signups],
      ["accounts-grid", results.sample_accounts],
      ["error", errorResult],
    ]) {
      const { context, page, frame } = await open({ width, theme, result });
      await settle(page);
      await frame.locator("main").waitFor();
      const file = path.join(outDir, `${name}-${width}-${theme}.png`);
      await page.screenshot({ path: file, fullPage: true });
      shots.push(file);

      // ---- checks that apply to every render ----
      const doc = await frame.locator("html").evaluate((el) => ({
        scrollWidth: el.scrollWidth,
        clientWidth: el.clientWidth,
        theme: el.dataset.theme,
        bodyBackground: getComputedStyle(document.body).backgroundColor,
      }));
      assert.ok(
        doc.scrollWidth <= doc.clientWidth,
        `${name} ${width} ${theme}: page scrolls sideways (${doc.scrollWidth} > ${doc.clientWidth})`,
      );
      assert.equal(doc.theme, theme, "follows the host theme");
      assert.equal(
        doc.bodyBackground,
        theme === "dark" ? "rgb(16, 30, 33)" : "rgb(246, 245, 239)",
        `${name}: theme colours`,
      );
      const visible = await frame.locator("main").innerText();
      if (name !== "error")
        assert.match(visible, /Production\s*\u00b7\s*Read only/, `${name}: target line`);
      if (name !== "error") assert.match(visible, /Sample data/, `${name}: sample label`);
      await context.close();
    }
  }
}

// ---- behaviour ------------------------------------------------------------------------------

{
  const { context, page, frame } = await open({
    width: 320,
    theme: "light",
    result: results.sample_accounts,
  });
  await settle(page);
  const grid = frame.getByRole("region", { name: "Result table" });
  const dims = await grid.evaluate((el) => ({ sw: el.scrollWidth, cw: el.clientWidth }));
  assert.ok(dims.sw > dims.cw, "the grid scrolls inside its frame at 320 px");
  // Rows are text, never markup.
  assert.equal(
    await frame.locator("table script, table img").count(),
    0,
    "markup in cells stays text",
  );
  const html = await frame.locator("tbody").innerText();
  assert.ok(html.includes("<script>window.parent.postMessage"), "script text is visible as text");
  assert.ok(html.includes("SENTINEL-INJECTION"), "instruction-like text is shown as data");
  assert.ok(html.includes("\\u{202e}Reversed name"), "bidi override is made visible");
  assert.ok((await frame.locator("td .null").count()) > 0, "NULL has its own marker");
  assert.ok((await frame.locator("td .empty").count()) > 0, "an empty string is not NULL");
  const log = await page.evaluate(() => window.hostLog);
  assert.equal(
    log.some(
      (e) =>
        e.message?.params === "owned" || (e.message?.method === undefined && e.message === "owned"),
    ),
    false,
  );
  assert.equal(
    log.filter((e) => e.unexpectedRequest).length,
    0,
    "the view sent only the messages it should",
  );
  const sent = new Set(
    log.filter((e) => e.direction === "view->host").map((e) => e.message.method),
  );
  for (const method of sent) {
    assert.ok(
      ["ui/initialize", "ui/notifications/initialized", "ui/notifications/size-changed"].includes(
        method,
      ),
      `unexpected message ${method}`,
    );
  }
  assert.ok(sent.has("ui/notifications/size-changed"), "reports its size");
  assert.ok((await frame.locator("details").count()) === 1, "SQL disclosure");
  await context.close();
}

{
  const { context, page, frame } = await open({
    width: 720,
    theme: "light",
    result: results.sample_signup_change,
  });
  await settle(page);
  // Chart, table alternative, SQL disclosure, date note.
  await frame.getByRole("img").first().waitFor();
  assert.match(
    await frame.getByRole("img").first().getAttribute("aria-label"),
    /Bar chart, 3 bars/,
  );
  const text = await frame.locator("main").innerText();
  assert.match(text, /\+19/);
  assert.match(text, /\u22123/);
  assert.match(text, /7\u201313 Dec 2026 with 14\u201320 Dec 2026/);
  await frame.getByRole("tab", { name: "Table" }).click();
  const headers = await frame.locator("th").allInnerTexts();
  assert.deepEqual(headers, ["country", "previous_week", "last_week", "absolute_change"]);
  await frame.getByRole("tab", { name: "Chart" }).click();
  await frame.locator("summary", { hasText: "SQL" }).click();
  assert.match(await frame.locator("pre").innerText(), /WITH bounds/);
  assert.match(await frame.locator("dl").innerText(), /last_week_start_utc\s*2026-12-14 00:00:00/);

  // Host context change, ping and teardown.
  await page.evaluate(() => window.setTheme("dark"));
  await page.waitForTimeout(100);
  assert.equal(await frame.locator("html").evaluate((el) => el.dataset.theme), "dark");
  assert.deepEqual((await page.evaluate(() => window.ping())).result, {});
  const torn = await page.evaluate(() => window.teardown());
  assert.deepEqual(torn.result, {});
  assert.match(await frame.locator("main").innerText(), /closed by the host/);
  await context.close();
}

{
  // A second result replaces the first.
  const { context, page, frame } = await open({
    width: 720,
    theme: "light",
    result: results.sample_signup_change,
  });
  await settle(page);
  await page.evaluate((r) => window.sendResult(r), results.sample_accounts);
  await frame.getByRole("region", { name: "Result table" }).waitFor();
  await context.close();
}

{
  // Cancelled and standalone.
  const { context, page, frame } = await open({
    width: 320,
    theme: "light",
    result: errorResult,
    cancel: true,
  });
  await settle(page);
  assert.match(await frame.locator("main").innerText(), /Cancelled/);
  await context.close();

  const standalone = await browser.newContext({ viewport: { width: 320, height: 600 } });
  const lone = await standalone.newPage();
  await lone.setContent(html);
  assert.match(await lone.locator("main").innerText(), /Open this from an MCP host/);
  await standalone.close();
}

{
  const { context, page, frame } = await open({
    width: 320,
    theme: "light",
    result: results.sample_weekly_signups,
  });
  await settle(page);
  // Line chart: legend at narrow width, table has all 24 rows (limit 50).
  assert.match(
    await frame.getByRole("img").first().getAttribute("aria-label"),
    /Line chart, 3 series: Austria, Italy, Slovenia/,
  );
  await frame.getByRole("tab", { name: "Table" }).click();
  assert.equal(await frame.locator("tbody tr").count(), 24);
  await context.close();
}

await browser.close();
assert.deepEqual(problems, [], `Browser reported problems:\n${problems.join("\n")}`);
console.log(`Rendered ${shots.length} screenshots in ${outDir}. All checks passed.`);
