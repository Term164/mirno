import { ResultChart } from "@mirno/views";
import type { Cell, ChartSpec, ResultColumn } from "@mirno/contracts";
import { describe, expect, it, vi } from "vitest";
import { page } from "vitest/browser";
import { render } from "vitest-browser-svelte";

vi.mock("../../../../packages/views/src/chart/draw", () => {
  throw new Error("the file is gone");
});

const columns: ResultColumn[] = [
  { id: "c", name: "country", type: "text", databaseType: "text" },
  { id: "g", name: "gain", type: "int", databaseType: "integer" },
];
const row = (country: string, gain: string): Cell[] => [
  { t: "text", v: country, truncated: false, bytes: country.length },
  { t: "int", v: gain },
];
const rows = [row("Slovenia", "19"), row("Italy", "5"), row("Austria", "-3")];
const chart: ChartSpec = {
  chart: "bar",
  xColumnId: "c",
  yColumnId: "g",
  title: "Signup gain",
  measure: "Absolute change",
};

describe("ResultChart without its library", () => {
  it("says so when the library does not load, and keeps the table", async () => {
    await render(ResultChart, { chart, columns, rows });
    await expect.element(page.getByText("The chart could not be drawn")).toBeVisible();
    await page.getByText("Show as table").click();
    await expect.element(page.getByRole("rowheader", { name: "Slovenia" })).toBeVisible();
  });
});
