import { MirnoClient } from "@mirno/contracts";
import { afterEach, beforeEach, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../App.svelte";
import { defaultLayout } from "../lib/layout";
import { prefs } from "../lib/prefs.svelte";
import { fixture } from "../lib/testing/fixtures";
import { createMemoryTransport } from "../lib/testing/memory-transport";

beforeEach(async () => {
  await page.viewport(1440, 900);
  prefs.setLayout({ ...defaultLayout(), agentOpen: true });
  prefs.setProvider("codex", null);
});

afterEach(() => {
  prefs.setLayout(defaultLayout());
  prefs.setProvider("codex", null);
});

it("offers a summary after a switch, and sends the text the person left", async () => {
  const { seed, open } = fixture("investigation");
  const transport = createMemoryTransport(seed, { agentDelayMs: 0, streamDelayMs: 0 });
  const client = new MirnoClient(transport);
  const screen = await render(App, { client, transport, startupError: null, initial: open });
  const review = screen.getByRole("button", { name: "Review summary" });
  await expect.element(screen.getByLabelText("Message the agent")).toBeVisible();
  await expect.element(review).not.toBeInTheDocument();

  await screen.getByRole("button", { name: /^Agent and model/ }).click();
  await screen.getByRole("menuitemradio", { name: /^Large/ }).click();
  await userEvent.keyboard("{Escape}");
  await review.click();
  const summary = screen.getByRole("textbox", { name: "Summary for Claude Code" });
  await expect.element(summary).toHaveFocus();
  await expect.element(summary).toHaveValue(expect.stringContaining("Question to Codex: "));
  await expect.element(screen.getByText("It leaves this device.")).toBeVisible();

  await screen.getByRole("button", { name: "Leave it out" }).click();
  await expect.element(review).toHaveFocus();
  await review.click();
  await summary.fill("Slovenia grew the most.");
  await screen.getByLabelText("Message the agent").fill("Go on");
  await screen.getByRole("button", { name: "Send" }).click();
  await screen.getByText("Summary you sent along").click();
  await expect.element(screen.getByText("Slovenia grew the most.")).toBeVisible();
  await expect.element(review).not.toBeInTheDocument();
});
