import type { CatalogTable } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { nameOf, naming, suggestedFor, withNames } from "./area-names";
import type { Area, Overview } from "./areas";

const ref = (name: string) => ({ schema: "main", name });
const table = (name: string) => ref(name) as CatalogTable;
const area = (key: string, ...names: string[]): Area => ({
  key: key && `main.${key}`,
  label: key || "Other tables",
  tables: names.map(table),
  rows: null,
});
const orders = area("orders", "orders", "order_items");
const named = (name: string, to: string) => ({ table: ref(name), name: to });

describe("the names of areas", () => {
  it("stand on the area that holds the table they were given for", () => {
    // Another table stands for the area now than when it was named.
    expect(nameOf(orders, [named("order_items", "Sales")])).toBe("Sales");
    expect(nameOf(orders, [named("users", "People")])).toBeNull();
  });

  it("go by the table that stands for the area when two of them meet", () => {
    expect(nameOf(orders, [named("order_items", "Lines"), named("orders", "Sales")])).toBe("Sales");
  });

  it("are not for the tables that belong nowhere", () => {
    expect(nameOf(area("", "odd"), [named("odd", "Odds")])).toBeNull();
  });

  it("take the place of the labels and leave the rest", () => {
    const overview: Overview = { areas: [orders, area("users", "users")], links: [] };
    const { areas } = withNames(overview, [named("orders", "Sales")]);
    expect(areas.map(({ key, label }) => [key, label])).toEqual([
      ["main.orders", "Sales"],
      ["main.users", "users"],
    ]);
  });

  it("are taken from an agent only where they say something new", () => {
    const users = area("users", "users", "user_roles");
    const given = [named("order_items", "Sales"), named("users", "users"), named("gone", "Gone")];
    expect(suggestedFor([orders, users], given)).toEqual([named("orders", "Sales")]);
  });

  it("are given to the table that stands for the area, and older ones in it go", () => {
    const kept = [named("order_items", "Lines"), named("users", "People")];
    expect(naming(orders, kept, " Sales ")).toEqual([
      named("order_items", ""),
      named("orders", "Sales"),
    ]);
    expect(naming(orders, [named("orders", "Lines")], "Sales")).toEqual([named("orders", "Sales")]);
    // An empty name, or the one it has by itself, brings that one back.
    expect(naming(orders, kept, " ")).toEqual([named("order_items", ""), named("orders", "")]);
    expect(naming(orders, kept, "orders")).toEqual([named("order_items", ""), named("orders", "")]);
  });
});
