import { describe, expect, it } from "vitest";
import { choicesFor, movedTo } from "../src/grid/choices";

const labels = (search: string, canBeNull = true) =>
  choicesFor(["inactive", "active", ""], canBeNull, search).map((choice) => choice.label);

describe("the values of a column", () => {
  it("keeps the order of the column, with NULL last and an empty text in quotes", () => {
    expect(labels("")).toEqual(["inactive", "active", '""', "NULL"]);
    expect(labels("", false)).toEqual(["inactive", "active", '""']);
  });

  it("finds by any part, first those that start with it", () => {
    expect(labels("ACT")).toEqual(["active", "inactive"]);
    expect(labels("nu")).toEqual(["NULL"]);
    expect(labels("x")).toEqual([]);
  });

  it("goes round at the ends, and starts at one of them", () => {
    expect(movedTo(-1, "ArrowDown", 3)).toBe(0);
    expect(movedTo(-1, "ArrowUp", 3)).toBe(2);
    expect(movedTo(2, "ArrowDown", 3)).toBe(0);
    expect(movedTo(0, "a", 3)).toBeNull();
    expect(movedTo(0, "Home", 3)).toBeNull();
    expect(movedTo(-1, "ArrowDown", 0)).toBeNull();
  });
});
