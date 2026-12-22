import "@mirno/views/theme.css";
import { createRawSnippet } from "svelte";
import { describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import Button from "./Button.svelte";

const label = createRawSnippet(() => ({ render: () => "<span>Draw chart</span>" }));

describe("Button", () => {
  it("runs on click and does not when disabled", async () => {
    const onclick = vi.fn();
    const screen = await render(Button, { onclick, children: label });
    await page.getByRole("button", { name: "Draw chart" }).click();
    expect(onclick).toHaveBeenCalledTimes(1);
    await screen.rerender({ disabled: true });
    await expect.element(page.getByRole("button")).toBeDisabled();
  });

  it("gives the primary variant the accent fill", async () => {
    await render(Button, { variant: "primary", children: label });
    const style = getComputedStyle(page.getByRole("button").element());
    expect(style.backgroundColor).toBe(style.borderColor);
    expect(style.minHeight).toBe("28px");
  });
});

describe("tokens", () => {
  it("define the card corner that cards use", () => {
    const value = getComputedStyle(document.documentElement).getPropertyValue(
      "--mirno-radius-card",
    );
    expect(value.trim()).not.toBe("");
  });
});
