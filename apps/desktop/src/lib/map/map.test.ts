import { defaults, type CatalogTable } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { chooseTables } from "./choose";
import { layoutMap, type MapBox, type MapLayout } from "./layout";

function table(name: string, pointsAt: readonly string[] = [], extraColumns = 0): CatalogTable {
  const column = (label: string, primaryKeyPosition: number | null = null) => ({
    name: label,
    databaseType: "bigint",
    primaryKeyPosition,
  });
  return {
    schema: "public",
    name,
    kind: "table",
    columns: [
      column("id", 1),
      ...pointsAt.map((other) => column(`${other}_id`)),
      ...Array.from({ length: extraColumns }, (_, at) => column(`extra_${at}`)),
    ],
    foreignKeys: pointsAt.map((other) => ({
      columns: [`${other}_id`],
      referencedTable: other,
      referencedColumns: ["id"],
    })),
  } as unknown as CatalogTable;
}

const names = (tables: readonly CatalogTable[]) => tables.map((t) => t.name);
const box = (layout: MapLayout, name: string): MapBox =>
  layout.boxes.find((b) => b.table.name === name)!;
const overlap = (a: MapBox, b: MapBox) =>
  a.x < b.x + b.width && b.x < a.x + a.width && a.y < b.y + b.height && b.y < a.y + a.height;

const shop = [
  table("accounts", [], 5),
  table("orders", ["accounts"]),
  table("items", ["orders", "products"]),
  table("products"),
  table("settings"),
];

describe("the tables of a map", () => {
  it("are the asked ones and those next to them", () => {
    expect(names(chooseTables(shop, ["public.orders"], null, 60).tables)).toEqual([
      "accounts",
      "orders",
      "items",
    ]);
  });

  it("are all of them when none is asked for, or the given ones", () => {
    expect(chooseTables(shop, [], null, 60).tables).toHaveLength(5);
    expect(names(chooseTables(shop, [], ["public.items"], 60).tables)).toEqual(["items"]);
  });

  it("are cut to the best connected, never to lose the one asked for", () => {
    const chosen = chooseTables(
      shop,
      ["public.settings"],
      names(shop).map((n) => `public.${n}`),
      3,
    );
    expect(names(chosen.tables)).toEqual(["orders", "items", "settings"]);
    expect(chosen.wanted).toBe(5);
  });
});

describe("the layout of a map", () => {
  const layout = layoutMap(shop, []);

  it("puts a table left of the one it points at", () => {
    expect(box(layout, "items").x).toBeLessThan(box(layout, "orders").x);
    expect(box(layout, "orders").x).toBeLessThan(box(layout, "accounts").x);
    expect(box(layout, "items").x).toBeLessThan(box(layout, "products").x);
  });

  it("lists the columns that connect a table and counts the others", () => {
    const accounts = box(layout, "accounts");
    expect(accounts.rows.map((row) => row.name)).toEqual(["id"]);
    expect(accounts.more).toBe(5);
    expect(box(layout, "items").rows.map((row) => row.name)).toEqual([
      "id",
      "orders_id",
      "products_id",
    ]);
  });

  it("draws one line for each foreign key between its tables", () => {
    expect(layout.lines).toHaveLength(3);
    expect(layoutMap([shop[1]!], []).lines).toHaveLength(0);
  });

  it("keeps every box inside, and none on top of another, also with many tables", () => {
    const wide = [
      table("hub"),
      ...Array.from({ length: defaults.limits.mapTablesMax - 11 }, (_, at) =>
        table(`leaf_${at}`, ["hub"]),
      ),
      ...Array.from({ length: 10 }, (_, at) => table(`alone_${at}`)),
    ];
    for (const map of [layout, layoutMap(wide, ["public.hub"])]) {
      for (const [at, a] of map.boxes.entries()) {
        expect(a.x).toBeGreaterThanOrEqual(0);
        expect(a.y).toBeGreaterThanOrEqual(0);
        expect(a.x + a.width).toBeLessThanOrEqual(map.width);
        expect(a.y + a.height).toBeLessThanOrEqual(map.height);
        for (const b of map.boxes.slice(at + 1)) expect(overlap(a, b)).toBe(false);
      }
    }
  });

  it("copes with tables that point at themselves and at each other", () => {
    const circle = [table("people", ["people", "teams"]), table("teams", ["people"])];
    const map = layoutMap(circle, []);
    expect(map.boxes).toHaveLength(2);
    expect(map.lines).toHaveLength(3);
    expect(map.lines.every((line) => !line.path.includes("NaN"))).toBe(true);
  });

  it("is empty without tables", () => {
    expect(layoutMap([], [])).toEqual({ width: 24, height: 0, boxes: [], lines: [] });
  });
});
