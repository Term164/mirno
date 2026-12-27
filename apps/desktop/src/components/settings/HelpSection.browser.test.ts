import { MirnoClient } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../../App.svelte";
import { prefs } from "../../lib/prefs.svelte";
import { fixture } from "../../lib/testing/fixtures";
import { createMemoryTransport } from "../../lib/testing/memory-transport";

beforeEach(() => page.viewport(1100, 800));
afterEach(() => prefs.setCheckForUpdates(false));

async function openWindow(help: { newestRelease?: string; publicPages?: boolean } = {}) {
  const { seed } = fixture("fresh");
  const transport = createMemoryTransport({ ...seed, ...help });
  await render(App, {
    client: new MirnoClient(transport),
    transport,
    startupError: null,
    initial: {},
  });
  return transport.service;
}

async function openHelp() {
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: "Help", exact: true }).click();
}

const updates = page.getByRole("region", { name: "Updates" });
const problem = page.getByRole("region", { name: "Report a problem" });
const newer = page.getByRole("button", { name: "Mirno 9.0.0 is available" });

describe("updates", () => {
  it("are looked for when a person asks, and lead to the download page", async () => {
    const service = await openWindow({ newestRelease: "9.0.0" });
    await openHelp();
    await expect.element(newer).not.toBeInTheDocument();
    await updates.getByRole("button", { name: "Check for updates" }).click();
    await expect.element(updates.getByText(/Mirno 9\.0\.0 is available\./)).toBeVisible();
    await updates.getByRole("button", { name: "Open the download page" }).click();
    await expect.poll(() => service.opened).toEqual(["releases"]);
  });

  it("are looked for at the start only once a person turned that on", async () => {
    await openWindow({ newestRelease: "9.0.0" });
    await openHelp();
    await updates.getByRole("checkbox", { name: "Check when Mirno starts" }).click();
    expect(prefs.checkForUpdates).toBe(true);
    await expect.element(newer).not.toBeInTheDocument();
    // A start knows only what was stored.
    prefs.checkForUpdates = false;
    prefs.load();
    await openWindow({ newestRelease: "9.0.0" });
    await expect.element(newer.first()).toBeVisible();
  });

  it("have a reason and no button while there are no public releases", async () => {
    await openWindow({ publicPages: false });
    await openHelp();
    await expect.element(updates.getByText(/no public releases yet/)).toBeVisible();
    await expect.element(updates.getByRole("button")).not.toBeInTheDocument();
    await expect
      .element(problem.getByRole("button", { name: "Open GitHub Issues" }))
      .not.toBeInTheDocument();
  });
});

describe("the problem report", () => {
  it("is shown before it is copied, and the log file opens in its folder", async () => {
    const service = await openWindow();
    await openHelp();
    const text = problem.getByRole("textbox", { name: "Problem report" });
    await expect.element(text).toHaveValue(expect.stringContaining("Mirno 0.1.0"));
    await expect.element(problem.getByRole("button", { name: "Copy report" })).toBeEnabled();
    await problem.getByRole("button", { name: "Show log file" }).click();
    await expect.poll(() => service.opened).toEqual(["logFile"]);
  });
});

describe("the menu bar of the system", () => {
  it("opens the help, the update check and the shortcuts in the window", async () => {
    const service = await openWindow({ newestRelease: "9.0.0" });
    await expect.element(page.getByRole("button", { name: "Settings", exact: true })).toBeVisible();
    service.emit({ kind: "menu", action: "reportProblem" });
    await expect.element(problem).toBeVisible();
    service.emit({ kind: "menu", action: "checkForUpdate" });
    await expect.element(updates.getByText(/Mirno 9\.0\.0 is available\./)).toBeVisible();
    service.emit({ kind: "menu", action: "showShortcuts" });
    await expect
      .element(page.getByRole("button", { name: "Shortcuts", exact: true }))
      .toHaveAttribute("aria-current", "page");
  });
});
