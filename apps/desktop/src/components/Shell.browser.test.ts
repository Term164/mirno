import { MirnoClient } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../App.svelte";
import { defaultLayout } from "../lib/layout";
import { prefs } from "../lib/prefs.svelte";
import { fixture } from "../lib/testing/fixtures";
import { createMemoryTransport } from "../lib/testing/memory-transport";

beforeEach(async () => {
  await page.viewport(1440, 900);
  prefs.setLayout({ ...defaultLayout(), agentOpen: false });
});

afterEach(() => {
  prefs.setLayout(defaultLayout());
});

function mountWindow() {
  const transport = createMemoryTransport(fixture("fresh").seed, { agentDelayMs: 0 });
  return render(App, {
    client: new MirnoClient(transport),
    transport,
    startupError: null,
  });
}

describe("New thread", () => {
  it("opens the agent pane from the project pane when the pane is hidden", async () => {
    const screen = await mountWindow();
    await expect.element(screen.getByRole("complementary", { name: "Project" })).toBeVisible();
    await expect
      .element(screen.getByRole("complementary", { name: "Agent" }))
      .not.toBeInTheDocument();
    await screen
      .getByRole("complementary", { name: "Project" })
      .getByRole("button", { name: /New thread/ })
      .click();
    await expect.element(screen.getByRole("complementary", { name: "Agent" })).toBeVisible();
  });
});

describe("closing a tab from the tab strip", () => {
  it("moves the focus to the tab in front", async () => {
    const screen = await mountWindow();
    const strip = screen.getByRole("tablist", { name: "Open tabs" });
    await screen.getByRole("button", { name: "New SQL tab" }).first().click();
    await expect.element(strip).toBeVisible();
    await screen.getByRole("button", { name: "New SQL tab" }).last().click();
    await expect.poll(() => strip.getByRole("tab").elements().length).toBe(2);
    const front = () => strip.element().querySelector<HTMLElement>('[aria-selected="true"]')!;
    front().focus();
    await userEvent.keyboard("{Delete}");
    await expect.poll(() => strip.getByRole("tab").elements().length).toBe(1);
    await expect.poll(() => document.activeElement).toBe(front());
  });
});
