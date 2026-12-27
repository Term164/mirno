import { MirnoClient } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../../App.svelte";
import { defaultLayout } from "../../lib/layout";
import { prefs } from "../../lib/prefs.svelte";
import { fixture, type FixtureName } from "../../lib/testing/fixtures";
import { createMemoryTransport } from "../../lib/testing/memory-transport";

beforeEach(async () => {
  await page.viewport(1440, 900);
  prefs.setLayout({ ...defaultLayout(), agentOpen: false });
});

afterEach(() => {
  prefs.setLayout(defaultLayout());
  prefs.setExplorerByName(false);
});

async function openExplorer(name: FixtureName = "large-database") {
  const { seed, open } = fixture(name);
  const transport = createMemoryTransport(seed, { agentDelayMs: 0 });
  const screen = await render(App, {
    client: new MirnoClient(transport),
    transport,
    startupError: null,
    initial: open,
  });
  const rail = screen.getByRole("complementary", { name: "Project" });
  await rail.getByRole("tab", { name: "Explorer" }).click();
  const tree = rail.getByRole("tree");
  await expect.element(tree).toBeVisible();
  return Object.assign(screen, { rail, tree });
}
type Screen = Awaited<ReturnType<typeof openExplorer>>;

const byArea = (screen: Screen) =>
  screen.rail.getByRole("button", { name: "Group tables by area" });
const rows = (screen: Screen) => screen.tree.getByRole("treeitem");
const row = (screen: Screen, name: RegExp) => screen.tree.getByRole("treeitem", { name });

describe("the Explorer of a large database", () => {
  it("lists areas, which open to their tables", async () => {
    const screen = await openExplorer();
    await expect.poll(() => rows(screen).elements().length).toBe(16);
    await row(screen, /^Area:\s*coupons\s*13/).click();
    await expect.poll(() => rows(screen).elements().length).toBe(29);
    await row(screen, /^coupon_codes/).click();
    await expect.element(screen.getByRole("tab", { name: /^coupon_codes/ })).toBeVisible();
  });

  it("goes back to the plain list, and remembers that", async () => {
    const screen = await openExplorer();
    await expect.element(byArea(screen)).toHaveAttribute("aria-pressed", "true");
    await byArea(screen).click();
    await expect.poll(() => rows(screen).elements().length).toBeGreaterThan(276);
    await expect.element(byArea(screen)).toHaveAttribute("aria-pressed", "false");
    prefs.load();
    expect(prefs.explorerByName).toBe(true);
  });

  it("shows an area on the map, from which Back leads to all of them", async () => {
    const screen = await openExplorer();
    await row(screen, /^Area:\s*coupons\s*13/).hover();
    await screen.rail.getByRole("button", { name: "Show coupons on the map" }).click();
    await expect
      .element(screen.getByRole("heading", { name: "coupons, 13 tables", exact: true }))
      .toBeVisible();
    await screen.getByRole("button", { name: "Back", exact: true }).click();
    await expect
      .element(screen.getByRole("heading", { name: "All 276 tables in 16 areas" }))
      .toBeVisible();
  });

  it("has the names that people give, and finds tables by them", async () => {
    const screen = await openExplorer();
    await screen.getByRole("button", { name: "Show how the tables of Local connect" }).click();
    const areas = screen.getByRole("list", { name: "Areas" });
    await areas.getByRole("button", { name: "Rename coupons" }).click();
    await userEvent.keyboard("Discounts{Enter}");
    await expect.element(row(screen, /^Area:\s*Discounts\s*13/)).toBeVisible();
    await screen.rail.getByRole("searchbox", { name: "Filter by name" }).fill("discounts");
    await expect.element(row(screen, /^coupon_codes/)).toBeVisible();
  });

  it("is the plain list where a database is small", async () => {
    const screen = await openExplorer("fresh");
    await expect.element(byArea(screen)).not.toBeInTheDocument();
  });
});
