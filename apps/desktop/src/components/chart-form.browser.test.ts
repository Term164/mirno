import type { ChartSpec, ResultColumn } from "@mirno/contracts";
import { describe, expect, it, vi } from "vitest";
import { render } from "vitest-browser-svelte";
import ChartBuilder from "./ChartBuilder.svelte";

const columns: ResultColumn[] = [
  { id: "c", name: "country", type: "text", databaseType: "text" },
  { id: "p", name: "plan", type: "text", databaseType: "text" },
  { id: "n", name: "accounts", type: "int", databaseType: "integer" },
];
const initial: ChartSpec = {
  chart: "bar",
  xColumnId: "c",
  yColumnId: "n",
  title: "accounts by country",
  measure: "Accounts today",
};

describe("ChartBuilder", () => {
  it("asks for the column that a share is split by before it draws", async () => {
    const onApply = vi.fn();
    const form = await render(ChartBuilder, { columns, initial, onApply });
    await form.getByRole("combobox", { name: "Type" }).selectOptions("share");
    await form.getByRole("button", { name: "Draw chart" }).click();
    expect(onApply).not.toHaveBeenCalled();
    await form.getByRole("combobox", { name: "Split by" }).selectOptions("p");
    await form.getByRole("button", { name: "Draw chart" }).click();
    expect(onApply).toHaveBeenCalledWith({ ...initial, chart: "share", seriesColumnId: "p" });
  });

  it("asks a histogram only for its values", async () => {
    const onApply = vi.fn();
    const form = await render(ChartBuilder, { columns, initial, onApply });
    await form.getByRole("combobox", { name: "Type" }).selectOptions("histogram");
    expect(form.container.querySelectorAll("select")).toHaveLength(2);
    await form.getByRole("button", { name: "Draw chart" }).click();
    expect(onApply).toHaveBeenCalledWith({
      chart: "histogram",
      yColumnId: "n",
      title: "How accounts spreads",
      measure: "Accounts today",
    });
  });
});
