import { MirnoClient } from "@mirno/contracts";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../App.svelte";
import { WINDOW_SCENES } from "../lib/testing/scenes";
import { prefs } from "../lib/prefs.svelte";
import { fixture } from "../lib/testing/fixtures";
import { createMemoryTransport } from "../lib/testing/memory-transport";

/** A window with the Chart tab of a table in front. */
async function chartTab(sql = "SELECT * FROM accounts", agentDelayMs = 0) {
  // Wide enough for the conversation to stand beside the tab.
  await page.viewport(1440, 900);
  const { seed, open } = fixture("fresh");
  const transport = createMemoryTransport(seed, { agentDelayMs });
  const client = new MirnoClient(transport);
  const request = vi.spyOn(client, "request");
  await render(App, { client, transport, startupError: null, initial: open });
  await page.getByRole("button", { name: "New SQL tab" }).first().click();
  await page.getByRole("textbox", { name: /SQL/ }).first().click();
  await userEvent.keyboard(sql);
  await page.getByRole("button", { name: /^Run/ }).first().click();
  await page.getByRole("tab", { name: "Chart" }).click();
  await expect.element(ask()).toBeVisible();
  const sent = () => request.mock.calls.map(([r]) => r).filter((r) => r.kind === "sendPrompt");
  return { sent };
}

const openConversation = () => page.getByRole("button", { name: "Ask the agent" }).click();
const ask = () => page.getByRole("region", { name: /What do you want to see|something else/ });
/** The chart itself, not the small signs around it. */
const drawn = () => answer().getByRole("img", { name: /chart/i });
const answer = () => page.getByRole("region", { name: "Chart from the agent" });

describe("the Chart tab", () => {
  // Whether the conversation is open is kept between windows.
  beforeEach(() => prefs.setLayout({ ...prefs.layout, agentOpen: null }));

  it("has the agent prepare a chart of the tab with one press", async () => {
    const { sent } = await chartTab();
    await ask().getByRole("button", { name: "Rows by status" }).click();
    await expect.element(drawn()).toBeVisible();
    await expect.element(answer().getByText("Rows by status").first()).toBeVisible();
    // The question goes with the tab, and the focus moves to where the answer comes.
    expect(sent()).toHaveLength(1);
    expect(sent()[0]).toMatchObject({
      text: "Count the rows by status and show them as a chart.",
      attachments: [expect.any(String)],
      summary: null,
    });
    await expect.element(answer()).toHaveFocus();
    // The answer stands here, so the conversation does not open beside it by itself.
    expect(page.getByRole("complementary", { name: "Agent" }).elements()).toHaveLength(0);
    // The tab the question was asked from stays in front.
    await expect.element(page.getByRole("tab", { name: "Chart" })).toBeVisible();
    await expect.element(ask()).toHaveAccessibleName("Want to see something else?");
  });

  it("takes the person's own words and leaves what they are writing elsewhere alone", async () => {
    const { sent } = await chartTab();
    await openConversation();
    const composer = page.getByRole("textbox", { name: "Message the agent" });
    await composer.fill("Something else entirely");
    const words = ask().getByRole("textbox", { name: "Describe a chart" });
    await words.fill("People by country");
    await userEvent.keyboard("{Enter}");
    await expect.element(drawn()).toBeVisible();
    expect(sent()[0]?.text).toMatch(/^People by country\n/);
    await expect.element(words).toHaveValue("");
    await expect.element(composer).toHaveValue("Something else entirely");
  });

  it("draws the chart once when the conversation stands beside it", async () => {
    await chartTab();
    await openConversation();
    await ask().getByRole("button", { name: "Rows by status" }).click();
    await expect.element(drawn()).toBeVisible();
    const pane = page.getByRole("complementary", { name: "Agent" });
    await expect
      .element(pane.getByText("Shown in the tab beside this conversation."))
      .toBeVisible();
    expect(pane.getByRole("img").elements()).toHaveLength(0);
  });

  it("can be stopped where it was started", async () => {
    await chartTab("SELECT * FROM accounts", 400);
    await ask().getByRole("button", { name: "Pick a chart for me" }).click();
    await expect.element(answer().getByText(/is preparing a chart/)).toBeVisible();
    await expect.element(ask().getByRole("button", { name: "Pick a chart for me" })).toBeDisabled();
    await answer().getByRole("button", { name: "Stop" }).click();
    await expect.element(answer().getByText("Stopped. Nothing further ran.")).toBeVisible();
    await expect.element(ask().getByRole("button", { name: "Pick a chart for me" })).toBeEnabled();
  });

  it("asks for access where the chart was asked for", async () => {
    await page.viewport(1440, 900);
    await WINDOW_SCENES["a chart that needs access"]!();
    // Beside the conversation the question stands there, and only once.
    const cards = page.getByRole("region", { name: "Access request" });
    expect(cards.elements()).toHaveLength(1);
    await page.getByRole("button", { name: "Collapse agent pane" }).click();
    const card = answer().getByRole("region", { name: "Access request" });
    await expect.element(card).toBeVisible();
    await expect.element(answer().getByText(/waits for your decision on access/)).toBeVisible();
    await card.getByRole("button", { name: /^Allow/ }).click();
    await expect.element(drawn()).toBeVisible();
  });

  it("says so when there is nothing to draw", async () => {
    await chartTab("SELECT 1");
    // One row gives no ideas. The agent may still be asked.
    expect(ask().getByRole("button").elements()).toHaveLength(2);
  });
});
