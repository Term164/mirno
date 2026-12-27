import { MirnoClient } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../App.svelte";
import { defaultLayout } from "../lib/layout";
import { prefs } from "../lib/prefs.svelte";
import { fixture, type FixtureName } from "../lib/testing/fixtures";
import { createMemoryTransport, type MemoryOptions } from "../lib/testing/memory-transport";

const mod = /Mac|iPhone|iPad/.test(navigator.platform) ? "Meta" : "Control";
const toTheRequest = `{${mod}>}{Shift>}A{/Shift}{/${mod}}`;

async function mountWindow(name: FixtureName, options: Partial<MemoryOptions> = {}) {
  const { seed, open } = fixture(name);
  const transport = createMemoryTransport(seed, { agentDelayMs: 0, confirmDelayMs: 0, ...options });
  const client = new MirnoClient(transport);
  const screen = await render(App, { client, transport, startupError: null, initial: open });
  const field = screen.getByRole("textbox", { name: "Message the agent" });
  await expect.element(field).toBeVisible();
  return { screen, field };
}

beforeEach(async () => {
  await page.viewport(1440, 900);
  prefs.setLayout(defaultLayout());
});
afterEach(() => prefs.setLayout(defaultLayout()));

describe("the question field", () => {
  const first = "Show weekly signups by country for the last eight complete weeks.";
  const second = "Which country gained the most signups last week?";

  async function asked() {
    const { screen, field } = await mountWindow("fresh");
    for (const question of [first, second]) {
      await field.fill(question);
      await userEvent.keyboard("{Enter}");
      await expect.element(screen.getByRole("button", { name: "Send" })).toBeInTheDocument();
      await expect.element(field).toHaveValue("");
      await expect.element(screen.getByText(question, { exact: true }).first()).toBeVisible();
    }
    return field;
  }

  it("brings back the last question with the up arrow, and the ones before", async () => {
    const field = await asked();
    await userEvent.keyboard("{ArrowUp}");
    await expect.element(field).toHaveValue(second);
    await userEvent.keyboard("{ArrowUp}");
    await expect.element(field).toHaveValue(first);
    await userEvent.keyboard("{ArrowUp}");
    await expect.element(field).toHaveValue(first);
    await userEvent.keyboard("{ArrowDown}");
    await expect.element(field).toHaveValue(second);
    await userEvent.keyboard("{ArrowDown}");
    await expect.element(field).toHaveValue("");
  });

  it("leaves alone what is being written", async () => {
    const field = await asked();
    await userEvent.keyboard("And in May?{ArrowUp}");
    await expect.element(field).toHaveValue("And in May?");
    await field.fill("");
    await userEvent.keyboard("{ArrowUp} Why?{ArrowUp}");
    await expect.element(field).toHaveValue(`${second} Why?`);
  });
});

describe("a request for access", () => {
  /** The simulated agent asks for it, so the service knows it and takes the answer. */
  async function requested() {
    const { screen, field } = await mountWindow("fresh", { asksOnLocal: true });
    await field.fill("Which country gained the most signups last week?");
    await userEvent.keyboard("{Enter}");
    const card = screen.getByRole("region", { name: "Access request" });
    await expect.element(card.getByRole("button", { name: "Deny" })).toBeVisible();
    return { screen, field, card };
  }

  it("leaves the focus where the person writes, and is answered with the keyboard", async () => {
    const { field, card } = await requested();
    await field.click();
    await userEvent.keyboard("And");
    await expect.element(field).toHaveFocus();

    await userEvent.keyboard(toTheRequest);
    await expect.element(card.getByRole("button", { name: "Deny" })).toHaveFocus();
    await userEvent.keyboard("{ArrowRight}");
    await expect.element(card.getByRole("button", { name: "Allow…" })).toHaveFocus();
    await userEvent.keyboard("{ArrowLeft}");
    await expect.element(card.getByRole("button", { name: "Deny" })).toHaveFocus();
    await userEvent.keyboard("{Enter}");
    await expect.element(card.getByText("Denied.")).toBeVisible();
    await expect.element(field).toHaveFocus();
    await expect.element(field).toHaveValue("And");
  });

  it("goes back to the field on Escape and stays open", async () => {
    const { field, card } = await requested();
    await field.click();
    await userEvent.keyboard(toTheRequest);
    await expect.element(card.getByRole("button", { name: "Deny" })).toHaveFocus();
    await userEvent.keyboard("{Escape}");
    await expect.element(field).toHaveFocus();
    await expect.element(card.getByRole("button", { name: "Deny" })).toBeVisible();
  });

  it("is found from another conversation", async () => {
    const { screen } = await requested();
    const deny = screen.getByRole("button", { name: "Deny" });
    await userEvent.keyboard(`{${mod}>}n{/${mod}}`);
    await expect.element(deny).not.toBeInTheDocument();
    await userEvent.keyboard(toTheRequest);
    await expect.element(deny).toHaveFocus();
  });

  it("is told to somebody who does not see it", async () => {
    const { screen } = await requested();
    await expect
      .element(screen.getByRole("alert").filter({ hasText: / is asking for access to / }))
      .toBeInTheDocument();
  });
});
