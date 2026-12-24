import "../app.css";
import { MirnoClient } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../App.svelte";
import { SPLIT_STEP_PX, defaultLayout } from "../lib/layout";
import { prefs } from "../lib/prefs.svelte";
import { fixture } from "../lib/testing/fixtures";
import { createMemoryTransport } from "../lib/testing/memory-transport";

beforeEach(async () => {
  await page.viewport(1440, 900);
  prefs.setLayout(defaultLayout());
  const transport = createMemoryTransport(fixture("fresh").seed, { agentDelayMs: 0 });
  await render(App, { client: new MirnoClient(transport), transport, startupError: null });
});

afterEach(() => prefs.setLayout(defaultLayout()));

const focus = (name: string, role: "button" | "separator" | "gridcell" = "button") =>
  (page.getByRole(role, { name }).first().element() as HTMLElement).focus();

describe("without a mouse", () => {
  it("runs a query, hears that it finished and walks through its rows", async () => {
    focus("New SQL tab");
    await userEvent.keyboard("{Enter}");
    // The editor is in a shadow root, so the page itself names only its host.
    const editor = page.getByRole("textbox", { name: /^SQL for/ });
    await expect.poll(() => editor.element().matches(":focus")).toBe(true);
    await userEvent.keyboard("SELECT * FROM accounts");
    await userEvent.keyboard("{Control>}{Enter}{/Control}{Meta>}{Enter}{/Meta}");
    await expect
      .element(page.getByRole("status").filter({ hasText: /^Query finished\. 240 rows in/ }))
      .toBeInTheDocument();
    const grid = page.getByRole("grid");
    (grid.element() as HTMLElement).focus();
    await userEvent.keyboard("{ArrowDown}{ArrowDown}");
    const active = grid.element().getAttribute("aria-activedescendant");
    expect(document.getElementById(active!)?.getAttribute("role")).toBe("gridcell");
  });

  it("reads what an icon does when the button gets the focus", async () => {
    await userEvent.keyboard("{Tab}");
    focus("Collapse project pane");
    await expect
      .element(page.getByRole("tooltip").filter({ hasText: "Collapse project pane" }))
      .toBeInTheDocument();
    await userEvent.keyboard("{Escape}");
    await expect.element(page.getByRole("tooltip")).not.toBeInTheDocument();
  });

  it("resizes a pane with the arrow keys and says how wide it is", async () => {
    const splitter = page.getByRole("separator", { name: "Resize project pane" });
    const width = () => Number(splitter.element().getAttribute("aria-valuenow"));
    const before = width();
    focus("Resize project pane", "separator");
    await userEvent.keyboard("{ArrowRight}");
    await expect.poll(width).toBe(before + SPLIT_STEP_PX.normal);
  });
});
