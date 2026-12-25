import type { ResultColumn } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { CANNOT_SORT } from "../src/grid/announce";
import { Announcer } from "../src/grid/announcer.svelte";
import { LoadedRows, PartOfTable } from "../src/grid/arrangement.svelte";
import type { WholeTable } from "../src/grid/whole";

const column = (name: string): ResultColumn => ({
  id: name,
  name,
  type: "text",
  databaseType: "text",
});
const COLUMNS = ["id", "name", "secret"].map(column);

beforeEach(() => void vi.useFakeTimers());
afterEach(() => void vi.useRealTimers());

describe("the loaded rows of a result", () => {
  const make = () => {
    const announcer = new Announcer();
    return { announcer, rows: new LoadedRows(() => COLUMNS, announcer) };
  };

  it("are sorted by the grid, one step further with each click", () => {
    const { announcer, rows } = make();
    rows.sortBy(1);
    expect(rows.here.sort).toEqual({ col: 1, direction: "asc" });
    expect(announcer.spoken).toContain("This does not change the query.");
    rows.sortBy(1);
    expect(rows.sort).toEqual({ col: 1, direction: "desc" });
    rows.sortBy(1);
    expect(rows.sort).toBeNull();
    expect(announcer.spoken).toBe("Sort cleared.");
  });

  it("are filtered once typing stops, or at once on request", () => {
    const { announcer, rows } = make();
    rows.filterInput = "an";
    rows.typed();
    expect(rows.here.filter).toBeNull();
    vi.runAllTimers();
    expect(rows.here.filter).toEqual({ text: "an", col: null });
    rows.filterInput = "ana";
    rows.search();
    expect(rows.here.filter?.text).toBe("ana");
    rows.clearFilter();
    expect(rows.here.filter).toBeNull();
    expect(announcer.spoken).toBe("Filter cleared.");
  });

  it("start over with the columns of another result", () => {
    const { rows } = make();
    rows.sortBy(0);
    rows.filterInput = "x";
    rows.filterColumn = 2;
    rows.search();
    rows.reset();
    expect(rows.here).toEqual({ sort: null, filter: null });
    expect([rows.filterInput, rows.filterColumn]).toEqual(["", null]);
  });
});

describe("a part of a table", () => {
  const make = (now: Partial<WholeTable> = {}) => {
    const announcer = new Announcer();
    const table = {
      sort: null,
      filter: null,
      columns: ["id", "name"],
      offset: 0,
      onSort: vi.fn(),
      onFilter: vi.fn(),
      ...now,
    };
    return {
      announcer,
      table,
      part: new PartOfTable(
        () => table,
        () => COLUMNS,
        announcer,
      ),
    };
  };

  it("is sorted by the database and never by the grid", () => {
    const { table, part } = make({ sort: { column: "name", direction: "asc" }, offset: 200 });
    expect(part.offset).toBe(200);
    expect(part.sort).toEqual({ col: 1, direction: "asc" });
    part.sortBy(1);
    expect(table.onSort).toHaveBeenLastCalledWith({ column: "name", direction: "desc" });
    part.clearSort();
    expect(table.onSort).toHaveBeenLastCalledWith(null);
    expect(part.here).toEqual({ sort: null, filter: null });
  });

  it("is not sorted or searched by a column whose values are hidden", () => {
    const { announcer, table, part } = make();
    part.sortBy(2);
    expect(table.onSort).not.toHaveBeenCalled();
    expect(announcer.spoken).toBe(CANNOT_SORT);
    expect(COLUMNS.map((each) => part.canFilter(each))).toEqual([true, true, false]);
  });

  it("is searched on request, and at once only when the field is emptied", () => {
    const { table, part } = make({ filter: { text: "an", column: "name" } });
    part.reset();
    expect([part.filterInput, part.filterColumn, part.waits]).toEqual(["an", 1, false]);
    part.filterInput = "ana";
    part.typed();
    expect(table.onFilter).not.toHaveBeenCalled();
    expect(part.waits).toBe(true);
    part.search();
    expect(table.onFilter).toHaveBeenLastCalledWith({ text: "ana", column: "name" });
    part.filterInput = "";
    part.typed();
    expect(table.onFilter).toHaveBeenLastCalledWith(null);
  });

  it("does not ask again for what it has", () => {
    const { table, part } = make({ filter: { text: "an", column: "name" } });
    part.reset();
    part.search();
    expect(table.onFilter).not.toHaveBeenCalled();
  });
});
