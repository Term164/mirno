import { MirnoClient } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../../App.svelte";
import { defaultLayout } from "../../lib/layout";
import { prefs } from "../../lib/prefs.svelte";
import { fixture } from "../../lib/testing/fixtures";
import { createMemoryTransport } from "../../lib/testing/memory-transport";

beforeEach(async () => {
  await page.viewport(1440, 900);
  prefs.setLayout({ ...defaultLayout(), agentOpen: false });
});

afterEach(() => {
  prefs.setLayout(defaultLayout());
});

async function openAreas() {
  const { seed, open } = fixture("large-database");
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
  await expect.element(screen.getByRole("list", { name: "Areas" })).toBeVisible();
  return Object.assign(screen, { service: transport.service });
}
type Screen = Awaited<ReturnType<typeof openAreas>>;

const area = (screen: Screen, name: string) =>
  screen.getByRole("list", { name: "Areas" }).getByRole("button", { name, exact: true });
const names = (screen: Screen) => [...screen.service.areaNames.values()].flat();

async function rename(screen: Screen, from: string, to: string): Promise<void> {
  await area(screen, `Rename ${from}`).click();
  await screen.getByRole("textbox", { name: `Name of ${from}` }).fill(to);
  await userEvent.keyboard("{Enter}");
}

describe("a name for an area", () => {
  it("is given on the area, and shows wherever the area does", async () => {
    const screen = await openAreas();
    await rename(screen, "orders", "Sales");
    await expect.element(area(screen, "Sales")).toBeVisible();
    await expect.poll(() => document.activeElement?.textContent?.trim()).toBe("Sales");
    expect(names(screen)).toEqual([
      { table: expect.objectContaining({ name: "orders" }), name: "Sales" },
    ]);
    await area(screen, "Sales").click();
    await expect
      .element(screen.getByRole("heading", { name: "Sales, 25 tables", exact: true }))
      .toBeVisible();
    await screen.getByRole("button", { name: "Back", exact: true }).click();
    await screen.getByRole("button", { name: "As a list" }).click();
    const row = screen.getByRole("row", { name: /^coupons/ });
    await expect.poll(() => row.element().textContent).toContain("Sales (1 foreign key)");
  });

  it("goes when it is emptied, and Escape changes nothing", async () => {
    const screen = await openAreas();
    await rename(screen, "orders", "Sales");
    await area(screen, "Rename Sales").click();
    await userEvent.keyboard("Other{Escape}");
    await expect.element(area(screen, "Sales")).toBeVisible();
    await rename(screen, "Sales", " ");
    await expect.element(area(screen, "orders")).toBeVisible();
    expect(names(screen)).toEqual([]);
  });

  it("cannot be given to the tables that belong nowhere", async () => {
    const screen = await openAreas();
    await expect.element(area(screen, "Other tables")).toBeVisible();
    await expect.element(area(screen, "Rename Other tables")).not.toBeInTheDocument();
  });
});

describe("names from the agent", () => {
  const suggest = (screen: Screen) => screen.getByRole("button", { name: "Suggest names" });
  const use = (screen: Screen) => screen.getByRole("button", { name: "Use these names" });

  it("are suggested, and used only when the person says so", async () => {
    const screen = await openAreas();
    await rename(screen, "orders", "Sales");
    await expect.element(area(screen, "Sales")).toBeVisible();
    await expect
      .poll(() => document.querySelector(".map")!.textContent)
      .toContain("The names of the tables go along.");
    await suggest(screen).click();
    await expect.element(use(screen)).toBeVisible();
    // They stand on the map to look at, with what the area is called without them.
    await expect.element(area(screen, "Users")).toBeVisible();
    expect(area(screen, "Users").element().closest("li")!.textContent).toContain("Now users");
    await expect.element(area(screen, "Sales")).toBeVisible();
    const asked = screen.service.log.findLast((request) => request.kind === "sendPrompt");
    const about = asked?.kind === "sendPrompt" ? asked.about : null;
    // The area with a name of the person and the other tables are left out.
    expect(about?.kind === "areas" && about.areas).toHaveLength(14);
    expect(names(screen)).toHaveLength(1);
    // The person can still put one right before using the rest.
    await rename(screen, "Users", "People");
    await expect.element(area(screen, "People")).toBeVisible();
    await use(screen).click();
    await expect.poll(() => names(screen).length).toBe(15);
    await expect.element(area(screen, "People")).toBeVisible();
    await expect.element(area(screen, "Products")).toBeVisible();
    await expect.element(area(screen, "Sales")).toBeVisible();
    await expect.element(use(screen)).not.toBeInTheDocument();
    // Every area has a name now.
    await expect.element(suggest(screen)).not.toBeInTheDocument();
  });

  it("can be thrown away", async () => {
    const screen = await openAreas();
    await suggest(screen).click();
    await expect.element(use(screen)).toBeVisible();
    await screen.getByRole("button", { name: "Discard", exact: true }).click();
    await expect.element(use(screen)).not.toBeInTheDocument();
    await expect.element(suggest(screen)).toBeVisible();
    await expect.element(area(screen, "users")).toBeVisible();
    expect(names(screen)).toEqual([]);
  });
});
