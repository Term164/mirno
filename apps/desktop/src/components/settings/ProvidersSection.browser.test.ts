import { MirnoClient } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../../App.svelte";
import { fixture } from "../../lib/testing/fixtures";
import type { MemoryOptions } from "../../lib/testing/memory/state";
import { createMemoryTransport } from "../../lib/testing/memory-transport";

async function openProviders(options: Partial<MemoryOptions> = {}) {
  await page.viewport(960, 720);
  const transport = createMemoryTransport(fixture("fresh").seed, { confirmDelayMs: 0, ...options });
  await render(App, {
    client: new MirnoClient(transport),
    transport,
    startupError: null,
    initial: {},
  });
  await page.getByRole("button", { name: "Settings", exact: true }).click();
  await page.getByRole("button", { name: "Providers", exact: true }).click();
  return transport.service;
}

const choose = () => page.getByRole("button", { name: "Choose the program of Claude Code" });
const find = () => page.getByRole("button", { name: "Let Mirno find the program of Claude Code" });
const picked = () => page.getByText("/Users/sample/.local/bin/agent");

describe("the program of an agent", () => {
  it("is shown, picked in a dialog and given back", async () => {
    const service = await openProviders();
    await expect.element(page.getByText("/opt/homebrew/bin/claude")).toBeVisible();
    await expect.element(find()).not.toBeInTheDocument();
    await choose().click();
    await expect.element(picked()).toBeVisible();
    await expect.element(page.getByText("Program · Chosen by you")).toBeVisible();
    // The window names the agent. It never sends a path.
    const asked = service.log.find((request) => request.kind === "chooseProgram");
    expect(asked).toEqual({ kind: "chooseProgram", providerId: "claude-code" });
    await find().click();
    await expect.element(page.getByText("/opt/homebrew/bin/claude")).toBeVisible();
    await expect.element(picked()).not.toBeInTheDocument();
    await expect.element(find()).not.toBeInTheDocument();
  });

  it("waits for the dialog, and a closed one changes nothing", async () => {
    await openProviders({ confirmDelayMs: 200, confirmChoice: "cancel" });
    await choose().click();
    await expect.element(page.getByText(/^Waiting for the program\./)).toBeVisible();
    await expect.element(choose()).toBeDisabled();
    await expect.element(choose()).toBeEnabled();
    await expect.element(page.getByText("/opt/homebrew/bin/claude")).toBeVisible();
  });

  it("says why a program was not taken", async () => {
    const service = await openProviders();
    service.providers = service.providers.map((p) => ({ ...p, program: null }));
    await choose().click();
    await expect
      .element(page.getByText("Claude Code has no program to choose here."))
      .toBeVisible();
  });
});
