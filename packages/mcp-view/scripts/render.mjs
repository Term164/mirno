// Renders the built view in a real browser through the minimal host page, checks it, and writes
// screenshots at 320 px and 720 px in light and dark.
//
//   node scripts/render.mjs [--out <dir>]
//
// Data comes from the real `mirno-mcp`, first with --demo and then paired with the real service,
// so this exercises the whole path: resources/read for the HTML, tools/call for the ticket, the
// host page for the protocol, and the view's own calls for the rows.
// Set MIRNO_CHROMIUM to use a browser that is already installed. Nothing is downloaded here.

import assert from "node:assert/strict";
import { mkdir } from "node:fs/promises";
import path from "node:path";
import axe from "axe-core";
import { chromium } from "playwright";
import { buildTools } from "../../../scripts/lib/tools.mjs";
import { App } from "../../../tests/agents/harness.mjs";
import { McpProcess, UI_URI } from "../../../tests/mcp/harness.mjs";
import { openView } from "../../../tests/mcp/host/host.mjs";

const outArg = process.argv.indexOf("--out");
const outDir = path.resolve(outArg > 0 ? (process.argv[outArg + 1] ?? ".") : "render-output");
await mkdir(outDir, { recursive: true });

// ---- get the HTML and the results from the server ----------------------------------------------

const tools = buildTools();
const server = new McpProcess(tools.mcp, ["--demo"]);
await server.initialize();
const html = (await server.request("resources/read", { uri: UI_URI })).result.contents[0].text;
const handles = ["sample_signup_change", "sample_weekly_signups", "sample_accounts"];
const results = {};
for (const resultId of handles) {
  results[resultId] = (await server.callTool("show_result", { resultId })).result;
}
const tableResult = (
  await server.callTool("show_result", { resultId: "sample_signup_change", view: "table" })
).result;
const errorServer = new McpProcess(tools.mcp);
await errorServer.initialize();
const errorResult = (await errorServer.callTool("show_result", { resultId: "x" })).result;
await errorServer.close();

// ---- drive the browser --------------------------------------------------------------------------

// MIRNO_CHROMIUM points at an installed Chromium or Chrome when Playwright's own download is absent.
const browser = await chromium.launch(
  process.env.MIRNO_CHROMIUM ? { executablePath: process.env.MIRNO_CHROMIUM } : {},
);
const problems = [];

const open = (options) => openView(browser, { server, html, problems, ...options });

async function settle(page) {
  await page.waitForFunction(() => window.hostState?.initialized === true);
  await page.waitForTimeout(350);
}

/** What a checker finds wrong with the view: names, contrast, structure and the size of targets. */
async function accessibilityProblems(frame) {
  // The policy of the view allows no script from outside. The browser's own tools may add one.
  return frame.locator("html").evaluate(async (root, source) => {
    new Function(source)();
    const { violations, passes } = await window.axe.run(root, {
      rules: { "target-size": { enabled: true } },
    });
    // Nothing wrong must not mean that nothing was looked at.
    if (passes.length === 0) return ["the checker found nothing to check"];
    return violations.flatMap(({ id, nodes }) =>
      nodes.map(({ target, failureSummary }) => `${id}: ${target.join(" ")}: ${failureSummary}`),
    );
  }, axe.source);
}

async function shoot(page, name) {
  const file = path.join(outDir, `${name}.png`);
  await page.screenshot({ path: file, fullPage: true });
  return file;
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
      shots.push(await shoot(page, `${name}-${width}-${theme}`));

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
      assert.deepEqual(await accessibilityProblems(frame), [], `${name} ${width} ${theme}`);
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
      [
        "ui/initialize",
        "ui/notifications/initialized",
        "ui/notifications/size-changed",
        "tools/call",
      ].includes(method),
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
    /^Bar chart\. Absolute change in signups.* 3 categories\./,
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
    /^Line chart\. Signups per week.* 8 points .* 3 series\./,
  );
  await frame.getByRole("tab", { name: "Table" }).click();
  assert.equal(await frame.locator("tbody tr").count(), 24);
  await context.close();
}

{
  // A host that does not pass calls on, and an agent that has stopped.
  for (const [passesCalls, stopped] of [
    [false, false],
    [true, true],
  ]) {
    const { context, page, frame } = await open({
      width: 320,
      theme: "light",
      result: results.sample_accounts,
      passesCalls,
      stopped,
    });
    await settle(page);
    assert.match(await frame.locator("main").innerText(), /Open Mirno to see this result/);
    if (stopped) shots.push(await shoot(page, "stopped-320-light"));
    await context.close();
  }
}
await server.close();

// ---- a paired program, with the real service and a database ----------------------------------

const app = await App.start(tools.bridge);
try {
  const { client } = await app.request({
    kind: "pairClient",
    projectId: "prj_lumen",
    name: "Stand-in host",
  });
  const paired = new McpProcess(client.start.program, client.start.arguments);
  await paired.initialize();
  const call = async (name, args) => (await paired.callTool(name, args)).result;

  /** SQLite gives a computed column no type, and this result has two pages. */
  const sql = `with recursive n(i) as (select 1 union all select i + 1 from n where i < 300)
select (select min(id) from accounts) + i as step, i * (150 - i) as height from n`;
  const reading = call("run_read_query", {
    connectionId: "con_lumen_production",
    title: "A curve",
    sql,
  });
  const { request } = await app.nextAgent("accessRequested");
  const { grant } = await app.request({
    kind: "resolveAccess",
    accessRequestId: request.id,
    allow: true,
    deniedColumns: [],
  });
  const text = (await reading).content[0].text;
  const resultId = /Result id: (\S+)\./.exec(text)[1];
  const [xColumnId, yColumnId] = [...text.matchAll(/"id":"([^"]+)"/g)].map((m) => m[1]);
  const chart = { chart: "line", xColumnId, yColumnId, title: "A curve", measure: "Height" };
  const result = await call("show_result", { resultId, chart });
  assert.equal(result.isError, undefined, JSON.stringify(result));

  const { context, page, frame, asked } = await open({
    server: paired,
    width: 720,
    theme: "dark",
    result,
  });
  await settle(page);
  const image = frame.getByRole("img").first();
  await image.waitFor();
  assert.match(await image.getAttribute("aria-label"), /300 points/);
  shots.push(await shoot(page, "paired-line-720-dark"));
  await frame.getByRole("tab", { name: "Table" }).click();
  assert.match(await frame.locator("main").innerText(), /Showing 50 of 300 rows/);
  assert.doesNotMatch(await frame.locator("main").innerText(), /Sample data/);
  assert.deepEqual(asked, [], "a person is not asked for rows they allowed");

  // The person closed the tab. The button brings it back and Mirno forward.
  const artifactId = /Tab id: (\S+)\./.exec(text)[1];
  await app.request({ kind: "closeArtifact", artifactId });
  await frame.getByRole("button", { name: "Open in Mirno" }).click();
  const opened = await app.next((e) => e.kind === "artifactRequested", "the tab");
  assert.equal(opened.artifact.id, artifactId);
  assert.deepEqual(asked, ["open_workspace"]);

  // The view is drawn again after the person took the access back.
  await app.request({ kind: "revokeGrant", grantId: grant.id });
  await frame.getByRole("button", { name: "Open in Mirno", disabled: false }).waitFor();
  await page.evaluate((r) => window.sendResult(r), result);
  await frame.getByText("Access to this result ended").waitFor();
  assert.equal(await frame.locator("table, [role=img]").count(), 0, "no row is left on screen");
  await context.close();
  await paired.close();
} finally {
  await app.stop();
}

await browser.close();
assert.deepEqual(problems, [], `Browser reported problems:\n${problems.join("\n")}`);
console.log(`Rendered ${shots.length} screenshots in ${outDir}. All checks passed.`);
