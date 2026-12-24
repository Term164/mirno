import { describe, expect, it } from "vitest";
import { Arrivals } from "./arrivals";

interface Item {
  id: string;
  v: number;
}

/** A request that stays out until `answer` is called. */
function held(list: Item[]) {
  let answer: () => void = () => undefined;
  const request = () => new Promise<Item[]>((resolve) => (answer = () => resolve(list)));
  return { request, answer: () => answer() };
}

describe("Arrivals", () => {
  it("returns the answer as it is when nothing arrived", async () => {
    const arrivals = new Arrivals<Item>();
    expect(await arrivals.fetch(async () => [{ id: "a", v: 1 }])).toEqual([{ id: "a", v: 1 }]);
  });

  it("keeps an item that arrived while the request was out over the older answer", async () => {
    const arrivals = new Arrivals<Item>();
    const out = held([
      { id: "a", v: 1 },
      { id: "b", v: 1 },
    ]);
    const answer = arrivals.fetch(out.request);
    arrivals.arrived({ id: "a", v: 2 });
    arrivals.arrived({ id: "c", v: 1 });
    out.answer();
    expect(await answer).toEqual([
      { id: "a", v: 2 },
      { id: "b", v: 1 },
      { id: "c", v: 1 },
    ]);
  });

  it("drops an item that went away meanwhile, and lets a later arrival bring it back", async () => {
    const arrivals = new Arrivals<Item>();
    const out = held([{ id: "a", v: 1 }]);
    const answer = arrivals.fetch(out.request);
    arrivals.gone("a");
    out.answer();
    expect(await answer).toEqual([]);

    const again = held([{ id: "a", v: 1 }]);
    const second = arrivals.fetch(again.request);
    arrivals.gone("a");
    arrivals.arrived({ id: "a", v: 3 });
    again.answer();
    expect(await second).toEqual([{ id: "a", v: 3 }]);
  });

  it("ignores what arrived before the request and stops watching after it", async () => {
    const arrivals = new Arrivals<Item>();
    arrivals.arrived({ id: "a", v: 9 });
    expect(await arrivals.fetch(async () => [{ id: "a", v: 1 }])).toEqual([{ id: "a", v: 1 }]);
    arrivals.arrived({ id: "a", v: 2 });
    expect(await arrivals.fetch(async () => [{ id: "a", v: 1 }])).toEqual([{ id: "a", v: 1 }]);
  });

  it("stops watching when the request fails", async () => {
    const arrivals = new Arrivals<Item>();
    await expect(arrivals.fetch(() => Promise.reject(new Error("lost")))).rejects.toThrow("lost");
    arrivals.arrived({ id: "a", v: 1 });
    expect(await arrivals.fetch(async () => [])).toEqual([]);
  });
});
