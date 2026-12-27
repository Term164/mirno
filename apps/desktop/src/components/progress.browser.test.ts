import { describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import type { UiMessage } from "../lib/state/conversation.svelte";
import { open } from "../lib/testing/harness";
import MessageHarness from "../lib/testing/MessageHarness.svelte";

const message = (state: "running" | "succeeded", summary: string): UiMessage => ({
  id: "msg_1",
  role: "agent",
  author: "Claude Code",
  target: null,
  parts: [
    {
      kind: "tool",
      activity: { callId: "a", tool: "run_read_query", summary, detail: null, state },
    },
  ],
  createdAt: new Date(Date.now() - 4_000).toISOString(),
  streaming: true,
  outcome: null,
  error: null,
  turnId: "turn_1",
});

describe("an answer in the making", () => {
  it("says once what the agent does now, with the time beside it", async () => {
    const { app } = await open("fresh");
    const screen = await render(MessageHarness, {
      app,
      message: message("running", "Running a query"),
      place: "conversation",
    });
    await expect.element(page.getByText(/^Running a query · \d+ s$/)).toBeVisible();
    expect(page.getByText(/Running a query/).elements()).toHaveLength(1);

    await screen.rerender({ message: message("succeeded", "Ran 1 query") });
    await expect.element(page.getByRole("button", { name: "Ran 1 query" })).toBeVisible();
    await expect.element(page.getByText(/^Working · \d+ s$/)).toBeVisible();
  });

  it("names only the tool in a tab, which says for itself that the agent works", async () => {
    const { app } = await open("fresh");
    const screen = await render(MessageHarness, {
      app,
      message: message("running", "Running a query"),
      place: "tab",
    });
    await expect.element(page.getByText(/^Running a query · \d+ s$/)).toBeVisible();
    await screen.rerender({ message: message("succeeded", "Ran 1 query") });
    await expect.element(page.getByRole("button", { name: "Ran 1 query" })).toBeVisible();
    expect(page.getByText(/^Working/).elements()).toHaveLength(0);
  });

  it("does not read the seconds aloud", async () => {
    const { app } = await open("fresh");
    await render(MessageHarness, {
      app,
      message: message("running", "Running a query"),
      place: "conversation",
    });
    await vi.waitFor(() =>
      expect(document.querySelector("[role='status'] [aria-hidden='true']")?.textContent).toMatch(
        /\d+ s/,
      ),
    );
  });
});
