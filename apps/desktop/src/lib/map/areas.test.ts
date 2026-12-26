import { defaults, type CatalogTable } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { REST, areasOf, type Overview } from "./areas";
import { arrange } from "./arrange";

function table(
  name: string,
  pointsAt: readonly string[] = [],
  { schema = "public", rows = null }: { schema?: string; rows?: number | null } = {},
): CatalogTable {
  return {
    schema,
    name,
    kind: "table",
    columns: [{ name: "id", databaseType: "bigint", primaryKeyPosition: 1 }],
    foreignKeys: pointsAt.map((other) => ({
      columns: [`${other}_id`],
      referencedTable: other,
      referencedColumns: ["id"],
    })),
    approximateRows: rows,
  } as unknown as CatalogTable;
}

const MOST = defaults.map.areas.most;
const held = (overview: Overview) =>
  overview.areas.map((area) => area.tables.map((t) => t.name).sort());
const named = (overview: Overview, label: string) =>
  overview.areas.find((area) => area.label === label)!;

const billing = [
  table("invoices", [], { rows: 1000 }),
  table("invoice_lines", ["invoices"], { rows: 5000 }),
  table("payments", ["invoices"]),
];
const shipping = [
  table("parcels", [], { rows: 20 }),
  table("parcel_events", ["parcels"], { rows: 200 }),
  table("labels", ["parcels", "invoices"], { rows: 30 }),
];

describe("the areas of a database", () => {
  it("are the tables that hang together through foreign keys", () => {
    const overview = areasOf([...billing, ...shipping], MOST);
    expect(held(overview)).toEqual([
      ["invoice_lines", "invoices", "payments"],
      ["labels", "parcel_events", "parcels"],
    ]);
  });

  it("are called like their best connected table, which comes first", () => {
    const overview = areasOf([...billing, ...shipping], MOST);
    expect(overview.areas.map((area) => area.label)).toEqual(["invoices", "parcels"]);
    expect(named(overview, "parcels").key).toBe("public.parcels");
    expect(named(overview, "parcels").tables[0]?.name).toBe("parcels");
  });

  it("know how many foreign keys lead from one to another", () => {
    const { links } = areasOf([...billing, ...shipping], MOST);
    expect(links).toEqual([{ between: ["public.invoices", "public.parcels"], keys: 1 }]);
  });

  it("add up the rows that are known, and say when none are", () => {
    const overview = areasOf([...billing, ...shipping], MOST);
    expect(named(overview, "invoices").rows).toBe(6000);
    expect(areasOf([table("a"), table("b", ["a"])], MOST).areas[0]?.rows).toBeNull();
  });

  it("take in a table without foreign keys by the first word of its name", () => {
    const overview = areasOf([...billing, ...shipping, table("invoice_notes")], MOST);
    expect(named(overview, "invoices").tables.map((t) => t.name)).toContain("invoice_notes");
  });

  it("are made from names alone where there are no foreign keys", () => {
    const overview = areasOf(
      ["audit_events", "audit_rules", "mail_queue", "mail_templates", "settings"].map((name) =>
        table(name),
      ),
      MOST,
    );
    expect(overview.areas.map((area) => area.label)).toEqual(["audit", "mail", "Other tables"]);
    expect(overview.areas.at(-1)?.key).toBe(REST);
  });

  it("do not mistake a word that most tables start with for an area", () => {
    const overview = areasOf(
      ["app_audit_events", "app_audit_rules", "app_mail_queue", "app_mail_templates"].map((name) =>
        table(name),
      ),
      MOST,
    );
    expect(overview.areas.map((area) => area.label)).toEqual(["audit", "mail"]);
  });

  it("read the words of a name in any way of writing them", () => {
    const overview = areasOf(
      ["AuditEvents", "auditRules", "Mail-Queue", "MAIL_TEMPLATES"].map((name) => table(name)),
      MOST,
    );
    expect(held(overview)).toEqual([
      ["AuditEvents", "auditRules"],
      ["MAIL_TEMPLATES", "Mail-Queue"],
    ]);
  });

  it("keep equal names in two schemas apart", () => {
    const overview = areasOf(
      ["north", "south"].flatMap((schema) => [
        table("orders", [], { schema }),
        table("items", ["orders"], { schema }),
      ]),
      MOST,
    );
    expect(overview.areas.map((area) => area.label)).toEqual(["north.orders", "south.orders"]);
  });

  it("are never more than fit, and lose no table", () => {
    const many = Array.from({ length: 40 }, (_, at) => [
      table(`hub${at}`),
      table(`leaf${at}`, [`hub${at}`]),
    ]).flat();
    const { areas } = areasOf(many, MOST);
    expect(areas).toHaveLength(MOST);
    expect(areas.at(-1)?.key).toBe(REST);
    expect(new Set(areas.flatMap((area) => area.tables)).size).toBe(many.length);
  });

  it("stay apart when every table points at the same one", () => {
    const parts = ["orders", "mail", "stock", "jobs"].flatMap((name) => [
      table(name, ["users"]),
      ...["a", "b", "c", "d"].map((part) => table(`${name}_${part}`, [name, "users"])),
    ]);
    const { areas } = areasOf([table("users"), ...parts], MOST);
    expect(areas.length).toBeGreaterThanOrEqual(4);
    for (const area of areas) expect(area.tables.length).toBeLessThanOrEqual(6);
  });

  it("are the same whatever order the tables come in", () => {
    const all = [...billing, ...shipping, table("settings"), table("mail_queue")];
    const plain = ({ areas }: Overview) => areas.map((area) => [area.key, area.label]);
    expect(plain(areasOf([...all].reverse(), MOST))).toEqual(plain(areasOf(all, MOST)));
  });

  it("are found quickly in a large database", () => {
    const large = Array.from({ length: 2000 }, (_, at) =>
      table(`t${at}`, at === 0 ? [] : [`t${Math.floor(at / 7)}`, `t${at % 40}`]),
    );
    const start = performance.now();
    const { areas } = areasOf(large, MOST);
    expect(performance.now() - start).toBeLessThan(1500);
    expect(areas.length).toBeGreaterThan(1);
  });

  it("are none without tables", () => {
    expect(areasOf([], MOST)).toEqual({ areas: [], links: [] });
  });
});

describe("the places of areas", () => {
  const chain = (names: readonly string[]) =>
    names.slice(1).map((name, at) => ({ between: [names[at]!, name] as const, keys: 1 }));

  it("put areas that are connected next to each other", () => {
    const keys = ["a", "x", "b", "y", "c", "z"];
    const placed = arrange(keys, chain(["a", "b", "c"]), 3);
    const cell = (key: string) => {
      const at = placed.indexOf(key);
      return { x: at % 3, y: Math.floor(at / 3) };
    };
    for (const [one, other] of [
      ["a", "b"],
      ["b", "c"],
    ]) {
      const [p, q] = [cell(one!), cell(other!)];
      expect(Math.abs(p.x - q.x) + Math.abs(p.y - q.y)).toBe(1);
    }
    expect([...placed].sort()).toEqual([...keys].sort());
  });

  it("leave the other tables at the end", () => {
    expect(arrange(["a", "b", REST], chain(["a", REST]), 2).at(-1)).toBe(REST);
  });

  it("do not draw a line across an area between two others", () => {
    const placed = arrange(["a", "b", "c", "d"], chain(["a", "c"]), 4);
    expect(Math.abs(placed.indexOf("a") - placed.indexOf("c"))).toBe(1);
  });
});
