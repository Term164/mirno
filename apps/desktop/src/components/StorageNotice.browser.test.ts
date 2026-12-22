import { describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import StorageNotice from "./StorageNotice.svelte";

describe("StorageNotice", () => {
  it("says nothing while conversations are kept", async () => {
    const screen = await render(StorageNotice, { storage: { kind: "kept" }, onDismiss: vi.fn() });
    expect(screen.container.textContent.trim()).toBe("");
  });

  it("says that nothing is saved, why, and stays", async () => {
    await render(StorageNotice, {
      storage: { kind: "sessionOnly", reason: "The credential store is locked." },
      onDismiss: vi.fn(),
    });
    await expect.element(page.getByText("Kept until you close Mirno")).toBeVisible();
    await expect.element(page.getByText(/The credential store is locked\./)).toBeVisible();
    await expect.element(page.getByRole("button")).not.toBeInTheDocument();
  });

  it("names the file earlier conversations are in, and can be put away", async () => {
    const onDismiss = vi.fn();
    await render(StorageNotice, {
      storage: { kind: "setAside", file: "mirno-unreadable-1.sqlite3" },
      onDismiss,
    });
    await expect.element(page.getByText(/mirno-unreadable-1\.sqlite3/)).toBeVisible();
    await page.getByRole("button", { name: "Dismiss" }).click();
    expect(onDismiss).toHaveBeenCalledOnce();
  });
});
