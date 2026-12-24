import { MirnoClient } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { page, userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import App from "../../App.svelte";
import { fixture } from "../../lib/testing/fixtures";
import { createMemoryTransport } from "../../lib/testing/memory-transport";

describe("the third-party notices", () => {
  it("open in the settings and scroll with the keyboard", async () => {
    await page.viewport(960, 720);
    const transport = createMemoryTransport(fixture("fresh").seed);
    await render(App, {
      client: new MirnoClient(transport),
      transport,
      startupError: null,
      initial: {},
    });
    await page.getByRole("button", { name: "Settings", exact: true }).click();
    await page.getByRole("button", { name: "About", exact: true }).click();
    const notices = page.getByRole("region", { name: "Third-party notices" });
    await expect.element(notices).not.toBeInTheDocument();
    await page.getByText("Third-party notices").click();
    await expect.element(notices).toBeVisible();

    const element = notices.element();
    // One part of each kind: compiled in, from the window, from the program, and a licence text.
    for (const part of ["SQLite", "@codemirror/view", "russh", "Mozilla Public License"])
      expect(element.textContent).toContain(part);
    expect(element.scrollHeight).toBeGreaterThan(element.clientHeight);
    await userEvent.keyboard("{Tab}");
    expect(document.activeElement).toBe(element);
    await userEvent.keyboard("{PageDown}");
    await expect.poll(() => element.scrollTop).toBeGreaterThan(0);
  });
});
