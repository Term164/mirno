// Opens the built site in a browser, with the headers it is served with, in each of its states: with
// a private repository, with a public one, and with a version that can be downloaded. Set MIRNO_CHROMIUM to use a browser that is already installed.

import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { after, before, describe, it } from "node:test";
import { largeTables } from "../../desktop/src/lib/testing/large.ts";
import { build, openBrowser, serve, site } from "../scripts/serve.mjs";

const root = join(site, "..", "..");
const read = (path) => readFileSync(join(root, path), "utf8");
const settings = JSON.parse(read("config/site.json"));
const { repository } = JSON.parse(read("config/defaults.json")).product;
const axe = readFileSync(createRequire(import.meta.url).resolve("axe-core/axe.min.js"), "utf8");

const STANDARDS = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"];
/** Wide, a tablet, a phone, the narrowest phone, and 1440 × 900 at 200%. */
const SCREENS = [
  { width: 1440, height: 900 },
  { width: 768, height: 1024 },
  { width: 390, height: 844 },
  { width: 320, height: 640 },
  { width: 720, height: 450 },
];
const THEMES = ["light", "dark"];
const STATES = ["private", "public", "released"];
const TOUCH_PX = 44;
/** The tests of the app run beside these, and need a browser as well. */
const PAGES_AT_ONCE = 4;

const servers = {};
let browser;

before(async () => {
  const folders = await Promise.all(STATES.map(build));
  for (const [i, state] of STATES.entries()) servers[state] = await serve(folders[i]);
  browser = await openBrowser();
});

after(async () => {
  await browser?.close();
  for (const server of Object.values(servers)) server.close();
});

/** Opens an address, and collects what the browser complains about and what it asks other hosts. */
async function open(state, path = "/", options = {}) {
  const { origin } = servers[state];
  const context = await browser.newContext({ viewport: SCREENS[0], ...options });
  const page = await context.newPage();
  const wrong = [];
  const missing = path !== "/";
  page.on("console", (message) => {
    const own = missing && message.text().includes("404");
    if (["error", "warning"].includes(message.type()) && !own) wrong.push(message.text());
  });
  page.on("pageerror", (error) => wrong.push(error.message));
  page.on("request", (request) => {
    if (!request.url().startsWith(origin)) wrong.push(`asks another host: ${request.url()}`);
  });
  page.on("response", (response) => {
    if (response.status() >= 400 && response.url() !== origin + path)
      wrong.push(`${response.status()}: ${response.url()}`);
  });
  await page.goto(origin + path, { waitUntil: "networkidle" });
  return { page, wrong, close: () => context.close() };
}

const hrefs = (page) =>
  page.locator("a[href]").evaluateAll((links) => links.map((link) => link.getAttribute("href")));

for (const state of STATES) {
  describe(`when it is ${state}`, { concurrency: PAGES_AT_ONCE }, () => {
    for (const path of ["/", "/no/such/page"]) {
      for (const viewport of SCREENS) {
        for (const colorScheme of THEMES) {
          it(`${path} can be used at ${viewport.width} × ${viewport.height}, ${colorScheme}`, async () => {
            const { page, wrong, close } = await open(state, path, { viewport, colorScheme });
            await page.evaluate(axe);
            wrong.push(
              ...(await page.evaluate(async (runOnly) => {
                const { violations } = await window.axe.run(document, {
                  runOnly,
                  resultTypes: ["violations"],
                });
                return violations.flatMap(({ id, nodes }) =>
                  nodes.map(({ target, failureSummary }) => `${id}: ${target}: ${failureSummary}`),
                );
              }, STANDARDS)),
              ...(await page.evaluate((least) => {
                const found = [];
                const wider = document.documentElement.scrollWidth - innerWidth;
                if (wider > 0) found.push(`the page is ${wider} px wider than the window`);
                const controls = [...document.querySelectorAll("a[href], button, [tabindex='0']")];
                for (const control of controls.filter((one) => one.checkVisibility())) {
                  const name = control.textContent.trim().slice(0, 40);
                  // A link inside a sentence is as high as its line.
                  const { height } = control.getBoundingClientRect();
                  if (!control.closest("p, code") && height < least)
                    found.push(`only ${height} px high: ${name}`);
                }
                return found;
              }, TOUCH_PX)),
            );
            assert.deepEqual(wrong, []);
            await close();
          });
        }
      }
    }

    it("shows where the focus of the keyboard is, in the order of the page", async () => {
      const { page, close } = await open(state);
      const wrong = [];
      let last = -Infinity;
      const count = await page.evaluate(
        () =>
          [...document.querySelectorAll("a[href], button, [tabindex='0']")].filter(
            (one) => one.checkVisibility() && one.tabIndex >= 0,
          ).length,
      );
      for (let i = 0; i < count; i += 1) {
        await page.keyboard.press("Tab");
        const { name, top, outline, style } = await page.evaluate(() => {
          const one = document.activeElement;
          const { outlineWidth, outlineStyle } = getComputedStyle(one);
          return {
            name: one.textContent.trim().slice(0, 40),
            top: one.getBoundingClientRect().top + scrollY,
            outline: parseFloat(outlineWidth),
            style: outlineStyle,
          };
        });
        if (style === "none" || outline < 2) wrong.push(`the focus does not show: ${name}`);
        if (top < last - 400) wrong.push(`the focus jumps back: ${name}`);
        last = top;
      }
      assert.deepEqual(wrong, []);
      await close();
    });

    it("leads nowhere that does not exist", async () => {
      const files = new Set(
        execFileSync("git", ["ls-files"], { cwd: root, encoding: "utf8" }).split("\n"),
      );
      const { url, branch } = repository;
      for (const path of ["/", "/no/such/page"]) {
        const { page, close } = await open(state, path);
        for (const href of await hrefs(page)) {
          if (href.startsWith(url)) {
            assert.notEqual(state, "private", `${href} cannot be opened by everyone`);
            if (href.startsWith(`${url}/releases/`)) {
              assert.equal(state, "released", `${href} is not there yet`);
              continue;
            }
            const file = href.slice(`${url}/blob/${branch}/`.length);
            assert.ok(href === url || files.has(file), `${file} is not in the repository`);
          } else if (/^\/?#/.test(href)) {
            const there = path === "/" || href.startsWith("#") ? page : (await open(state)).page;
            const id = href.replace(/^\/?#/, "");
            assert.equal(
              await there.locator(`[id="${id}"]`).count(),
              1,
              `nothing has the id ${id}`,
            );
          } else if (href.startsWith("/")) {
            const { status } = await fetch(servers[state].origin + href);
            assert.equal(status, 200, href);
          } else {
            assert.equal(href, "https://rustup.rs", "a new address needs a look by hand");
          }
        }
        await close();
      }
    });

    it("can be read without scripts", async () => {
      const { page, wrong, close } = await open(state, "/", { javaScriptEnabled: false });
      for (const text of ["Make production less scary.", "+19", "14–20 Dec", "GROUP BY"])
        assert.ok(await page.getByText(text).first().isVisible(), `${text} cannot be seen`);
      assert.equal(await page.locator("button:visible").count(), 0);
      assert.deepEqual(wrong, []);
      await close();
    });
  });
}

describe("the page", () => {
  it("says nothing about the repository while it is private", async () => {
    const { page, close } = await open("private");
    assert.doesNotMatch(await page.content(), /github/i);
    await close();
  });

  it("offers what the build makes for the system of the visitor, once there is something", async () => {
    const { version } = JSON.parse(read("apps/site/package.json"));
    const { name } = JSON.parse(read("config/defaults.json")).product;
    const { bundle } = JSON.parse(read("apps/desktop/src-tauri/tauri.bundle.conf.json"));
    const oldest = parseInt(bundle.macOS.minimumSystemVersion, 10);
    const windows = "Mozilla/5.0 (Windows NT 10.0; Win64; x64)";
    for (const { system, kind, needs, warns, options } of [
      { system: "macOS", kind: "aarch64.dmg", needs: `macOS ${oldest} or later`, warns: false },
      {
        system: "Windows",
        kind: "x64-setup.exe",
        needs: "Windows 10 or later",
        warns: true,
        options: { userAgent: windows },
      },
    ]) {
      const { page, close } = await open("released", "/", options);
      const link = page.getByRole("link", { name: `Download for ${system}` });
      await link.waitFor();
      assert.equal(
        await link.getAttribute("href"),
        `${repository.url}/releases/download/v${version}/${name}_${version}_${kind}`,
      );
      assert.equal(await page.getByRole("link", { name: /^download/i }).count(), 1);
      assert.equal(
        await page.getByRole("link", { name: "All platforms" }).getAttribute("href"),
        `${repository.url}/releases/tag/v${version}`,
      );
      const text = await page.locator("body").innerText();
      assert.doesNotMatch(text, /no downloads yet/i);
      assert.ok(text.includes(needs));
      assert.equal(/not signed[^]*Run anyway/.test(text), warns, `the warning, on ${system}`);
      await close();
    }
    const before = await open("public");
    assert.equal(await before.page.getByRole("link", { name: /download/i }).count(), 0);
    await before.close();
  });

  it("switches the views of the sample with the arrow keys", async () => {
    const { page, close } = await open("public");
    const shown = () => page.getByRole("tabpanel").getAttribute("aria-labelledby");
    const height = () => page.evaluate(() => document.body.scrollHeight);
    const before = await height();
    await page.getByRole("tab", { name: "Chart" }).focus();
    await page.keyboard.press("ArrowRight");
    assert.equal(await shown(), "tab-SQL");
    assert.equal(await height(), before, "the page moves");
    await page.keyboard.press("Home");
    assert.equal(await shown(), "tab-Table");
    assert.equal(await height(), before, "the page moves");
    await close();
  });

  it("copies a command", async () => {
    const { page, close } = await open("public", "/", {
      permissions: ["clipboard-read", "clipboard-write"],
    });
    await page.getByRole("button", { name: "Copy pnpm dev:desktop" }).click();
    await page.getByRole("status").filter({ hasText: "Copied" }).waitFor();
    assert.equal(await page.evaluate(() => navigator.clipboard.readText()), "pnpm dev:desktop");
    await close();
  });

  it("names the versions and the numbers that the documents name", async () => {
    const { page, close } = await open("public");
    const works = await page.locator("#works").innerText();
    const table = read("docs/capabilities.md").replace(/ +/g, " ");
    for (const [name, accepted, tested] of [
      ["PostgreSQL", "14", "18"],
      ["MySQL", "8.0.16", "8.4"],
    ]) {
      assert.ok(works.includes(`${name} ${accepted} or later`));
      assert.ok(works.includes(`${name} ${tested}`));
      assert.ok(table.includes(`| ${name} | ${accepted} or later | ${tested} |`), name);
    }
    const totals = read("docs/fixtures.md").replace(/ +/g, " ");
    await page.getByRole("tab", { name: "Table" }).click();
    for (const row of await page.getByRole("tabpanel").getByRole("row").allInnerTexts()) {
      const cells = row.split(/\s*\t\s*/);
      if (cells[0] !== "Country") assert.ok(totals.includes(`| ${cells.join(" | ")} |`), row);
    }
    await close();
  });

  it("counts the tables of the map as the sample does", async () => {
    const { page, close } = await open("public");
    const heading = await page.locator("#around h2").innerText();
    assert.match(heading, new RegExp(`\\b${largeTables().length} tables\\b`));
    await close();
  });

  it("says of Codex what the documents say", async () => {
    const unseen = /has not answered a real question/;
    assert.match(read("docs/agents.md"), unseen, "say on the site that Codex answers");
    const { page, close } = await open("public");
    assert.match(await page.locator("#agents").innerText(), unseen);
    assert.match(await page.locator("#works").innerText(), unseen);
    await close();
  });

  it("makes no promise that the design language rules out", async () => {
    for (const state of STATES) {
      const { page, close } = await open(state);
      const text = await page.locator("body").innerText();
      assert.doesNotMatch(text, /100 ?%|always reversible|stays local|download now|€|\$\d/i);
      if (state !== "released") assert.doesNotMatch(text, /download for/i);
      await close();
    }
  });
});
