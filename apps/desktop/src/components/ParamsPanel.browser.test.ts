import type { QueryParam } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-svelte";
import ParamsPanel from "./ParamsPanel.svelte";

const param = (value: QueryParam["value"] = null): QueryParam => ({
  label: "id",
  type: "int",
  value,
});

/** Shows the panel the way a tab does: what it reports comes back as its input. */
async function panel(params: QueryParam[]) {
  let current = params;
  const props = () => ({
    params: current,
    missingPrompt: false,
    onChange: (index: number, next: QueryParam) => {
      current = current.map((p, i) => (i === index ? next : p));
      void screen.rerender(props());
    },
  });
  const screen = await render(ParamsPanel, props());
  return {
    values: () => current.map((p) => p.value),
    set: async (next: QueryParam[]) => {
      current = next;
      await screen.rerender(props());
    },
  };
}

const field = (index: number) => page.getByRole("textbox").nth(index);

describe("ParamsPanel", () => {
  it("never shows a value the tab does not have", async () => {
    const shown = await panel([param(), param()]);
    await field(1).fill("42");
    expect(shown.values()[1]).toEqual({ t: "int", v: "42" });
    await shown.set([param(), param()]);
    await expect.element(field(1)).toHaveValue("");
    await shown.set([param(), param({ t: "int", v: "7" })]);
    await expect.element(field(1)).toHaveValue("7");
  });

  it("keeps an entry that is not valid yet and says why", async () => {
    const shown = await panel([param()]);
    await field(0).fill("4x");
    await expect.element(field(0)).toHaveValue("4x");
    await expect.element(page.getByText("Use whole digits, such as 42.")).toBeVisible();
    expect(shown.values()).toEqual([null]);
  });

  it("brings the typed value back when NULL is taken back", async () => {
    const shown = await panel([param()]);
    await field(0).fill("42");
    await page.getByRole("checkbox").click();
    expect(shown.values()).toEqual([{ t: "null" }]);
    await page.getByRole("checkbox").click();
    expect(shown.values()).toEqual([{ t: "int", v: "42" }]);
    await expect.element(field(0)).toHaveValue("42");
  });
});
