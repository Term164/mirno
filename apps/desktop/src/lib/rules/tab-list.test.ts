import { describe, expect, it } from "vitest";
import { countOutOfView, shownWithin, tabListLabel } from "./tab-list";

describe("the list of open tabs", () => {
  const frame = { start: 100, end: 500 };

  it("counts a mark as shown only when all of it is inside the strip", () => {
    expect(shownWithin({ start: 100, end: 130 }, frame)).toBe(true);
    expect(shownWithin({ start: 480, end: 510 }, frame)).toBe(false);
    expect(shownWithin({ start: 60, end: 90 }, frame)).toBe(false);
    expect(shownWithin({ start: 470.4, end: 500.6 }, frame)).toBe(true);
  });

  it("counts the new results a person would have to scroll to", () => {
    const marks = [
      { start: 120, end: 150 },
      { start: 520, end: 550 },
      { start: 900, end: 930 },
    ];
    expect(countOutOfView(marks, frame)).toBe(2);
    expect(countOutOfView([], frame)).toBe(0);
  });

  it("says how many tabs are open, and when one out of view has something new", () => {
    expect(tabListLabel(1, 0)).toBe("1 open tab. Show the list");
    expect(tabListLabel(7, 0)).toBe("7 open tabs. Show the list");
    expect(tabListLabel(7, 1)).toBe(
      "7 open tabs. 1 tab out of view has a new result. Show the list",
    );
    expect(tabListLabel(7, 2)).toBe(
      "7 open tabs. 2 tabs out of view have a new result. Show the list",
    );
  });
});
