import { MirnoClient } from "@mirno/contracts";
import { afterEach, describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../../App.svelte";
import { fixture, type FixtureName } from "../../lib/testing/fixtures";
import { createMemoryTransport } from "../../lib/testing/memory-transport";

async function open(name: FixtureName) {
  await page.viewport(960, 720);
  const transport = createMemoryTransport(fixture(name).seed, { confirmDelayMs: 0 });
  await render(App, {
    client: new MirnoClient(transport),
    transport,
    startupError: null,
    initial: {},
  });
  return transport.service;
}

async function openPrograms() {
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: "Programs", exact: true }).click();
}

const question = () => page.getByRole("complementary", { name: "Questions from programs" });

afterEach(() => vi.restoreAllMocks());

describe("paired programs in the window", () => {
  it("shows what to start after a person confirmed, and copies it", async () => {
    await open("fresh");
    await openPrograms();
    await expect.element(page.getByText("No program is paired.")).toBeVisible();
    await expect.element(page.getByRole("button", { name: "Pair…" })).toBeDisabled();
    await page.getByLabelText("Program name").fill("My editor");
    await page.getByRole("button", { name: "Pair…" }).click();
    await expect.element(page.getByText("--pairing")).toBeVisible();
    const copied = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue();
    await page.getByRole("button", { name: "Copy JSON" }).click();
    await expect.element(page.getByRole("button", { name: "Copied" })).toBeVisible();
    expect(JSON.parse(copied.mock.calls[0]![0]).mcpServers.mirno.args[0]).toBe("--pairing");
    await page.getByRole("button", { name: "Remove My editor" }).click();
    await expect.element(page.getByText("No program is paired.")).toBeVisible();
  });

  it("asks over the work, names the program, and goes away once answered", async () => {
    const service = await open("program-request");
    await expect.element(question()).toBeVisible();
    await expect.element(question().getByText("T3 Code is asking for access")).toBeVisible();
    await expect.element(question().getByText("Send rows to T3 Code")).toBeVisible();
    await expect.element(question().getByRole("button", { name: "Allow…" })).toBeInViewport();
    await question().getByRole("button", { name: "Deny" }).click();
    await expect.element(question()).not.toBeInTheDocument();
    expect(service.grants).toEqual([]);
  });

  it("leads from settings to a question that waits", async () => {
    await open("program-request");
    await openPrograms();
    await page.getByRole("button", { name: "Show the question" }).click();
    await expect.element(page.getByRole("dialog")).not.toBeInTheDocument();
    await expect.element(question().getByRole("button", { name: "Allow…" })).toBeVisible();
  });
});
