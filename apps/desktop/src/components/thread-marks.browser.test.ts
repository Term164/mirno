import { MirnoClient } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../App.svelte";
import { defaultLayout } from "../lib/layout";
import { prefs } from "../lib/prefs.svelte";
import { fixture } from "../lib/testing/fixtures";
import { createMemoryTransport, type MemoryOptions } from "../lib/testing/memory-transport";

const question = "Which country gained the most signups last week?";

/** Asks in one conversation and goes on to another one at once. */
async function askedAndLeft(options: Partial<MemoryOptions>) {
  const transport = createMemoryTransport(fixture("fresh").seed, options);
  const client = new MirnoClient(transport);
  const screen = await render(App, { client, transport, startupError: null });
  const field = screen.getByRole("textbox", { name: "Message the agent" });
  await field.fill(question);
  await userEvent.keyboard("{Enter}");
  await expect.element(screen.getByRole("article")).toBeInTheDocument();
  const threads = screen.getByRole("complementary", { name: "Project" });
  await threads.getByRole("button", { name: /^New thread/ }).click();
  await expect.element(screen.getByRole("article")).not.toBeInTheDocument();
  const row = threads.getByRole("button", { name: new RegExp(`^${question.slice(0, 20)}`) });
  return { screen, row };
}

beforeEach(async () => {
  await page.viewport(1440, 900);
  prefs.setLayout(defaultLayout());
});
afterEach(() => prefs.setLayout(defaultLayout()));

describe("the list of threads", () => {
  it("marks an answer that came while another one was open, until it is looked at", async () => {
    const { screen, row } = await askedAndLeft({ agentDelayMs: 40 });
    await expect.element(row.getByText("new")).toBeVisible();
    await row.click();
    await expect.element(screen.getByRole("article")).toBeVisible();
    await expect.element(row.getByText("new")).not.toBeInTheDocument();
  });

  it("marks a thread that waits for a decision, also while it is open", async () => {
    const { screen, row } = await askedAndLeft({ agentDelayMs: 0, asksOnLocal: true });
    await expect.element(row.getByText("asks you")).toBeVisible();
    await row.click();
    await expect.element(row.getByText("asks you")).toBeVisible();
    await screen.getByRole("button", { name: "Deny" }).click();
    await expect.element(row.getByText("asks you")).not.toBeInTheDocument();
  });

  it("does not mark an answer that was read as it came", async () => {
    const transport = createMemoryTransport(fixture("fresh").seed, { agentDelayMs: 0 });
    const client = new MirnoClient(transport);
    const screen = await render(App, { client, transport, startupError: null });
    await screen.getByRole("textbox", { name: "Message the agent" }).fill(question);
    await userEvent.keyboard("{Enter}");
    await expect.element(screen.getByRole("article")).toBeVisible();
    await expect.element(screen.getByRole("article")).toHaveAttribute("aria-busy", "false");
    const threads = screen.getByRole("complementary", { name: "Project" });
    await threads.getByRole("button", { name: /^New thread/ }).click();
    await expect.element(screen.getByRole("article")).not.toBeInTheDocument();
    expect(threads.getByText("new", { exact: true }).elements()).toHaveLength(0);
  });
});
