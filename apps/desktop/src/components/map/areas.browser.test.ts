import { MirnoClient, defaults } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../../App.svelte";
import { defaultLayout } from "../../lib/layout";
import { prefs } from "../../lib/prefs.svelte";
import { fixture } from "../../lib/testing/fixtures";
import { createMemoryTransport, type MemorySeed } from "../../lib/testing/memory-transport";

beforeEach(async () => {
  await page.viewport(1440, 900);
  prefs.setLayout({ ...defaultLayout(), agentOpen: false });
});

afterEach(() => {
  prefs.setLayout(defaultLayout());
});

async function openAreas(change: (seed: MemorySeed) => void = () => undefined) {
  const { seed, open } = fixture("large-database");
  change(seed);
  const transport = createMemoryTransport(seed, { agentDelayMs: 0 });
  const screen = await render(App, {
    client: new MirnoClient(transport),
    transport,
    startupError: null,
    initial: open,
  });
  const rail = screen.getByRole("complementary", { name: "Project" });
  await rail.getByRole("tab", { name: "Explorer" }).click();
  await screen.getByRole("button", { name: "Show how the tables of Local connect" }).click();
  return Object.assign(screen, { service: transport.service });
}
type Screen = Awaited<ReturnType<typeof openAreas>>;

const ALL = "All 276 tables in 16 areas";
const heading = (screen: Screen, name: string) =>
  screen.getByRole("heading", { name, exact: true });
const areas = (screen: Screen) => screen.getByRole("list", { name: "Areas" });
const area = (screen: Screen, name: string) =>
  areas(screen).getByRole("button", { name, exact: true });
const card = (screen: Screen, name: string) => area(screen, name).element().closest("li")!;

describe("the areas of a large database", () => {
  it("stand in for its tables, with how much each holds", async () => {
    const screen = await openAreas();
    await expect.element(heading(screen, ALL)).toBeVisible();
    expect(areas(screen).getByRole("listitem").elements()).toHaveLength(defaults.map.areas.most);
    expect(card(screen, "orders").textContent).toContain("25 tables, ~4.2M rows");
    expect(card(screen, "orders").textContent).toContain("order_items");
    expect(document.querySelector(".map .box")).toBeNull();
  });

  it("are larger where there are more rows", async () => {
    const screen = await openAreas();
    await expect.element(area(screen, "orders")).toBeVisible();
    const width = (name: string) => card(screen, name).getBoundingClientRect().width;
    expect(width("campaigns")).toBeGreaterThan(width("orders"));
    expect(width("orders")).toBeGreaterThan(width("suppliers"));
  });

  it("open to their tables, those to the ones next to them, and Back leads out", async () => {
    const screen = await openAreas();
    await area(screen, "orders").click();
    await expect.element(heading(screen, "orders, 25 tables")).toBeVisible();
    const map = screen.getByRole("group", { name: /^Map of/ });
    expect(map.element().querySelectorAll(".box")).toHaveLength(25);
    await map.getByRole("button", { name: "order_items", exact: true }).click();
    await expect.element(heading(screen, "order_items and 3 connected tables")).toBeVisible();
    const back = screen.getByRole("button", { name: "Back", exact: true });
    await back.click();
    await expect.element(heading(screen, "orders, 25 tables")).toBeVisible();
    await back.click();
    await expect.element(heading(screen, ALL)).toBeVisible();
    await expect.element(back).not.toBeInTheDocument();
  });

  it("come back at once from anywhere", async () => {
    const screen = await openAreas();
    await area(screen, "orders").click();
    await screen
      .getByRole("group", { name: /^Map of/ })
      .getByRole("button", { name: "order_items", exact: true })
      .click();
    await screen.getByRole("button", { name: "Show all areas" }).click();
    await expect.element(heading(screen, ALL)).toBeVisible();
  });

  it("can be used from the keyboard, which keeps its place", async () => {
    const screen = await openAreas();
    const focused = () => document.activeElement?.textContent?.trim();
    await expect.element(area(screen, "orders")).toBeVisible();
    area(screen, "orders").element().focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(heading(screen, "orders, 25 tables")).toBeVisible();
    await expect.poll(focused).toBe("orders");
    screen.getByRole("button", { name: "Back", exact: true }).element().focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(heading(screen, ALL)).toBeVisible();
    await expect.poll(focused).toBe("orders");
    // The other tables have none that stands for them.
    area(screen, "Other tables").element().focus();
    await userEvent.keyboard("{Enter}");
    await expect.element(heading(screen, "Other tables, 14 tables")).toBeVisible();
    await expect.poll(() => document.activeElement?.matches(".map .box button")).toBe(true);
  });

  it("say in a list what the lines show", async () => {
    const screen = await openAreas();
    await screen.getByRole("button", { name: "As a list" }).click();
    const row = screen.getByRole("row", { name: /^coupons/ });
    await expect.element(row).toBeVisible();
    expect(row.element().textContent).toContain("13 tables, ~44.7K rows");
    expect(row.element().textContent).toContain("orders (1 foreign key)");
    await row.getByRole("button", { name: "coupons" }).click();
    await expect.element(heading(screen, "coupons, 13 tables")).toBeVisible();
  });

  it("point out the lines of the one under the pointer", async () => {
    const screen = await openAreas();
    await expect.element(area(screen, "coupons")).toBeVisible();
    expect(document.querySelectorAll(".map .link.loud")).toHaveLength(0);
    await area(screen, "coupons").hover();
    await expect.poll(() => document.querySelectorAll(".map .link.loud").length).toBe(1);
  });

  it("divide again when one holds more tables than a map", async () => {
    const screen = await openAreas((seed) => {
      const like = seed.tables!.find((table) => table.foreignKeys.length === 0)!;
      const words = ["north", "south", "east", "west"];
      seed.tables = [
        ...seed.tables!,
        ...Array.from({ length: 80 }, (_, at) => ({
          ...like,
          name: `sensor_${words[at % 4]}_${at}`,
        })),
      ];
    });
    await area(screen, "sensor").click();
    await expect.element(heading(screen, "sensor, 80 tables in 4 areas")).toBeVisible();
    await area(screen, "north").click();
    await expect.element(heading(screen, "north, 20 tables")).toBeVisible();
  });

  it("fit beside the conversation, and nothing lies over anything", async () => {
    prefs.setLayout({ ...defaultLayout(), agentOpen: true });
    await page.viewport(1200, 800);
    const screen = await openAreas();
    await expect.element(area(screen, "orders")).toBeVisible();
    const pane = document.querySelector<HTMLElement>(".map .area")!;
    expect(pane.scrollWidth).toBeLessThanOrEqual(pane.clientWidth);
    const boxes = [...document.querySelectorAll(".map .areas li")].map((li) =>
      li.getBoundingClientRect(),
    );
    for (const [at, a] of boxes.entries()) {
      for (const b of boxes.slice(at + 1)) {
        const apart =
          a.right <= b.left || b.right <= a.left || a.bottom <= b.top || b.bottom <= a.top;
        expect(apart).toBe(true);
      }
    }
  });

  it("can give way to every table where a map holds them all", async () => {
    const screen = await openAreas((seed) => {
      seed.tables = seed.tables!.slice(0, 50);
    });
    await expect.element(areas(screen)).toBeVisible();
    await screen.getByRole("button", { name: "Show every table" }).click();
    await expect.element(heading(screen, "All 50 tables")).toBeVisible();
    await screen.getByRole("button", { name: "Back", exact: true }).click();
    await expect.element(areas(screen)).toBeVisible();
  });
});
