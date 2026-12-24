import type { Cell, ChartSpec, ResultColumn } from "@mirno/contracts";
import { ResultChart } from "@mirno/views";
import { describe, expect, it, vi } from "vitest";
import { render } from "vitest-browser-svelte";

/** Holds the library back until the test lets it in. */
const library = vi.hoisted(() => {
  let arrive = () => {};
  const arrived = new Promise<void>((done) => (arrive = done));
  return { arrive, arrived };
});

vi.mock("../../../../packages/views/src/chart/draw", async (original) => {
  await library.arrived;
  return original();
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

describe("ResultChart", () => {
  it("keeps the place of the chart while its library loads, and then draws", async () => {
    const { container } = await render(ResultChart, { chart, columns, rows });
    const plot = container.querySelector<HTMLElement>(".plot");
    const height = plot?.offsetHeight;
    expect(height).toBeGreaterThan(0);
    expect(plot?.querySelector("svg")).toBeNull();

    library.arrive();
    await vi.waitFor(() => expect(plot?.querySelectorAll("svg path").length).toBeGreaterThan(3));
    expect(plot?.textContent).toContain("Slovenia");
    expect(plot?.offsetHeight).toBe(height);
  });
});
