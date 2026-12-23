import { describe, expect, it, vi } from "vitest";
import { userEvent } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import InlineRename from "./InlineRename.svelte";

async function mount() {
  const onCommit = vi.fn();
  const onCancel = vi.fn();
  const screen = await render(InlineRename, { value: "Old", label: "Name", onCommit, onCancel });
  return { screen, onCommit, onCancel };
}

describe("InlineRename", () => {
  it("takes the focus when it opens", async () => {
    const { screen } = await mount();
    await expect.element(screen.getByRole("textbox", { name: "Name" })).toHaveFocus();
  });

  it("saves once on Enter, also when the blur follows", async () => {
    const { screen, onCommit, onCancel } = await mount();
    await userEvent.fill(screen.getByRole("textbox", { name: "Name" }), "New");
    await userEvent.keyboard("{Enter}");
    (document.activeElement as HTMLElement).blur();
    expect(onCommit).toHaveBeenCalledExactlyOnceWith("New");
    expect(onCancel).not.toHaveBeenCalled();
  });

  it("never saves on Escape, also when the blur follows", async () => {
    const { screen, onCommit, onCancel } = await mount();
    await userEvent.fill(screen.getByRole("textbox", { name: "Name" }), "New");
    await userEvent.keyboard("{Escape}");
    (document.activeElement as HTMLElement).blur();
    expect(onCommit).not.toHaveBeenCalled();
    expect(onCancel).toHaveBeenCalledOnce();
  });

  it("saves once on blur", async () => {
    const { screen, onCommit } = await mount();
    await userEvent.fill(screen.getByRole("textbox", { name: "Name" }), "New");
    (document.activeElement as HTMLElement).blur();
    (document.activeElement as HTMLElement).blur();
    expect(onCommit).toHaveBeenCalledExactlyOnceWith("New");
  });
});
