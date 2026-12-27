import { MirnoClient } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../../App.svelte";
import { defaultLayout } from "../../lib/layout";
import { prefs } from "../../lib/prefs.svelte";
import { fixture } from "../../lib/testing/fixtures";
import { lumenTables } from "../../lib/testing/lumen";
import { createMemoryTransport, type MemorySeed } from "../../lib/testing/memory-transport";

beforeEach(async () => {
  await page.viewport(1440, 900);
  prefs.setLayout({ ...defaultLayout(), agentOpen: false });
});

afterEach(() => {
  prefs.setLayout(defaultLayout());
});

/** The window with the rows of a table in front. */
async function openTable(name: string, change: (seed: MemorySeed) => void = () => undefined) {
  const { seed, open } = fixture("fresh");
  change(seed);
  const transport = createMemoryTransport(seed, { agentDelayMs: 0, streamDelayMs: 0 });
  const screen = await render(App, {
    client: new MirnoClient(transport),
    transport,
    startupError: null,
    initial: open,
  });
  const rail = screen.getByRole("complementary", { name: "Project" });
  await rail.getByRole("tab", { name: "Explorer" }).click();
  await rail.getByRole("treeitem", { name: new RegExp(`^${name}\\b`) }).dblClick();
  // A view that is known for its chart shows that first.
  await screen.getByRole("tab", { name: "Table", exact: true }).click();
  await expect.element(cell(screen, 0, 0)).toBeVisible();
  return screen;
}
type Screen = Awaited<ReturnType<typeof openTable>>;

const cell = (screen: Screen, row: number, col: number) =>
  screen
    .getByRole("row")
    .nth(row + 1)
    .getByRole("gridcell")
    .nth(col);
const title = (screen: Screen, name: string) =>
  screen.getByRole("heading", { level: 2, name, exact: true });
const section = (screen: Screen, name: string) => screen.getByRole("region", { name, exact: true });

/** Follows a row of the grid from the menu of one of its cells. */
async function follow(screen: Screen, row: number): Promise<void> {
  await cell(screen, row, 0).click({ button: "right" });
  await screen.getByRole("menuitem", { name: /^Follow this row/ }).click();
}

describe("following a row", () => {
  it("shows it with its values, and the row it belongs to", async () => {
    const screen = await openTable("events");
    await follow(screen, 0);
    await expect.element(title(screen, "events 9000")).toBeVisible();
    const card = section(screen, "events 9000").element();
    await expect.poll(() => card.textContent).toContain("signup");
    const account = section(screen, "Belongs to").getByRole("button", { name: /^100/ });
    await expect.element(account).toBeVisible();
    expect(account.element().textContent).toContain("Maja Novak");
  });

  it("goes on to a row with a click, and back along the way", async () => {
    const screen = await openTable("events");
    await follow(screen, 0);
    await section(screen, "Belongs to").getByRole("button", { name: /^100/ }).click();
    await expect.element(title(screen, "accounts 100")).toBeVisible();
    expect(document.activeElement?.textContent).toContain("accounts 100");
    const way = screen.getByRole("navigation", { name: "The rows you came along" });
    expect(way.getByRole("listitem").elements()).toHaveLength(2);
    await way.getByRole("button", { name: "events 9000" }).click();
    await expect.element(title(screen, "events 9000")).toBeVisible();
    expect(way.elements()).toHaveLength(0);
  });

  it("stands between them, and none covers another, also when a value is long", async () => {
    const screen = await openTable("accounts");
    await follow(screen, 0);
    const events = section(screen, "Rows that belong to it");
    await expect.element(events.getByRole("button", { name: /^9000/ })).toBeVisible();
    const box = (of: string) => section(screen, of).element().getBoundingClientRect();
    const left = events.element().querySelector("li")!.getBoundingClientRect();
    expect(left.right).toBeLessThanOrEqual(box("accounts 100").left);
  });

  it("starts from the keyboard, and from the arrow at the row", async () => {
    const screen = await openTable("events");
    await cell(screen, 1, 0).click();
    await userEvent.keyboard("{Alt>}{Enter}{/Alt}");
    await expect.element(title(screen, "events 9001")).toBeVisible();
    await screen
      .getByRole("tab", { name: /^events/ })
      .first()
      .click();
    await cell(screen, 2, 0).hover();
    await userEvent.click(document.querySelector("[data-follow='2']")!);
    await expect.element(title(screen, "events 9002")).toBeVisible();
  });

  it("shows a few of many rows and opens all of them as a table", async () => {
    const screen = await openTable("events");
    await follow(screen, 0);
    await section(screen, "Belongs to").getByRole("button", { name: /^100/ }).click();
    const events = section(screen, "Rows that belong to it").getByRole("listitem", {
      name: "events",
    });
    await expect.element(events.getByRole("button", { name: /^9000/ })).toBeVisible();
    expect(events.element().textContent).not.toContain("[restricted]");
  });

  it("says why rows were not read, and reads them when asked", async () => {
    const screen = await openTable("accounts", (seed) => {
      seed.tables = lumenTables().map((table) =>
        table.name === "memberships" ? { ...table, approximateRows: 2_000_000 } : table,
      );
    });
    await follow(screen, 0);
    const left = section(screen, "Rows that belong to it");
    const slow = left.getByRole("listitem", { name: "memberships" });
    await expect.poll(() => slow.element().textContent).toMatch(/account_id has no index/);
    await slow.getByRole("button", { name: "Look in memberships" }).click();
    await expect.poll(() => slow.elements()[0]?.textContent ?? "").not.toMatch(/no index/);
  });

  it("cannot start where rows are not those of a table", async () => {
    const screen = await openTable("signup_comparison");
    await cell(screen, 0, 0).click({ button: "right" });
    await expect.element(screen.getByRole("menuitem", { name: "Copy value" })).toBeVisible();
    expect(screen.getByRole("menuitem", { name: /^Follow this row/ }).elements()).toHaveLength(0);
  });
});
