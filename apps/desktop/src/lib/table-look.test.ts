import type { CatalogTable, Dialect } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { lumenTables } from "./testing/lumen";
import {
  FIRST_LOOK,
  hasStableOrder,
  isPart,
  pagerOf,
  readLook,
  writeLook,
  type TableLook,
} from "./table-look";

const tables = lumenTables();
const accounts = tables.find((table) => table.name === "accounts")!;
const DIALECTS: Dialect[] = ["sqlite", "postgres", "mysql"];
const look = (change: Partial<TableLook> = {}): TableLook => ({
  ...FIRST_LOOK,
  limit: 3,
  ...change,
});

describe("writeLook", () => {
  it("reads the first rows in the order of the key", () => {
    expect(writeLook("sqlite", accounts, look()).sql).toBe(
      'SELECT *\nFROM "accounts"\nORDER BY "id"\nLIMIT 3',
    );
  });

  it("names the schema where there are several, and quotes as the server does", () => {
    const { sql } = writeLook("mysql", accounts, look());
    expect(sql).toContain(`FROM \`${accounts.schema}\`.\`accounts\``);
  });

  it("sorts by the column and then by the key, so pages do not share rows", () => {
    const order = { column: "country", direction: "desc" as const };
    expect(writeLook("sqlite", accounts, look({ order, offset: 6 })).sql).toMatch(
      /ORDER BY "country" DESC, "id"\nLIMIT 3 OFFSET 6$/,
    );
  });

  it("sends the text of a filter as a value, with its wildcards as plain characters", () => {
    const filter = { text: "50%_!'", column: "email" };
    const { sql, params } = writeLook("postgres", accounts, look({ filter }));
    expect(sql).toContain(`WHERE CAST("email" AS text) ILIKE $1 ESCAPE '!'`);
    expect(params.map((param) => param.value)).toMatchObject([{ t: "text", v: "%50!%!_!!'%" }]);
  });

  it("never asks about a restricted column", () => {
    for (const dialect of DIALECTS) {
      const { sql } = writeLook(dialect, accounts, look({ filter: { text: "a", column: null } }));
      expect(sql).toContain("country");
      expect(sql.startsWith("SELECT *")).toBe(dialect === "sqlite");
      expect(sql).not.toContain("recovery_code");
    }
  });

  it("names the columns when the database hides the restricted one", () => {
    const columns = accounts.columns.filter((column) => !column.restricted);
    const hidden = { ...accounts, columns, hasRestrictedColumns: true };
    const open = { ...hidden, hasRestrictedColumns: false };
    expect(writeLook("mysql", hidden, look()).sql).toMatch(/^SELECT `id`, `email`/);
    expect(writeLook("mysql", open, look()).sql).toMatch(/^SELECT \*/);
  });

  it("gives MySQL one value for each placeholder", () => {
    const filter = { text: "a", column: null };
    const { sql, params } = writeLook("mysql", accounts, look({ filter }));
    expect(params).toHaveLength(sql.split("?").length - 1);
    expect(writeLook("sqlite", accounts, look({ filter })).params).toHaveLength(1);
  });
});

describe("readLook", () => {
  const looks: TableLook[] = [
    look(),
    look({ offset: 9 }),
    look({ order: { column: "id", direction: "asc" } }),
    look({ order: { column: "id", direction: "desc" }, offset: 3 }),
    look({ filter: { text: "a!%b_", column: null } }),
    look({
      filter: { text: "x", column: "country" },
      order: { column: "email", direction: "asc" },
      offset: 12,
    }),
  ];

  it.each(DIALECTS)("knows every look it wrote for %s", (dialect) => {
    for (const table of tables)
      for (const one of table === accounts ? looks : [look()])
        expect(readLook(dialect, tables, writeLook(dialect, table, one))).toEqual({
          table,
          look: one,
        });
  });

  it("leaves a statement alone that a person changed", () => {
    const { sql, params } = writeLook("sqlite", accounts, looks[5]!);
    for (const changed of [
      sql.replace("SELECT *", "SELECT id"),
      sql.replace("LIMIT 3", "LIMIT 0"),
      `${sql} -- mine`,
      sql.replace("LIKE", "NOT LIKE"),
      sql.replace('"accounts"', '"nothing"'),
    ])
      expect(readLook("sqlite", tables, { sql: changed, params })).toBeNull();
    const [value] = params;
    const own = { ...value!, value: { ...value!.value!, v: "%x%y%" } as never };
    expect(readLook("sqlite", tables, { sql, params: [own] })).toBeNull();
    expect(readLook("sqlite", tables, { sql, params: [] })).toBeNull();
  });
});

describe("what stands below the rows", () => {
  const of = (rows: number, change: Partial<TableLook> = {}, table: CatalogTable = accounts) =>
    pagerOf({ table, look: look(change) }, { rows, truncated: false });
  const big = { ...accounts, approximateRows: 1041 };

  it("is needed once the rows are not the whole table", () => {
    const size = { rows: 2, truncated: false };
    expect(isPart(look(), size)).toBe(false);
    expect(isPart(look(), { rows: 3, truncated: false })).toBe(true);
    expect(isPart(look(), { rows: 2, truncated: true })).toBe(true);
    expect(isPart(look({ offset: 3 }), size)).toBe(true);
    expect(isPart(look({ filter: { text: "a", column: null } }), size)).toBe(true);
  });

  it("says which rows these are, and leads to the next ones", () => {
    const first = of(3, {}, big);
    expect(first.text).toBe("Rows 1 to 3 of about 1,041");
    expect(first.previous).toBeNull();
    expect(first.next).toMatchObject({ offset: 3, limit: 3 });
    expect(first.all).toMatchObject({ offset: 0, limit: 50000 });
    const last = of(2, { offset: 1038 }, big);
    expect(last).toMatchObject({ text: "Rows 1,039 to 1,040", next: null });
    expect(last.previous).toMatchObject({ offset: 1035 });
  });

  it("does not give a number it does not have", () => {
    const filter = { text: "a", column: null };
    expect(of(3, { filter }, big).text).toBe("Matching rows 1 to 3. There may be more");
    expect(of(2, { filter }).text).toBe("All 2 matching rows");
    expect(of(1, { filter }).text).toBe("1 matching row");
    expect(of(0, { filter }).text).toBe("No matching rows");
    expect(of(3, {}, { ...accounts, approximateRows: null }).text).toBe(
      "Rows 1 to 3. There may be more",
    );
    expect(of(3, {}, { ...accounts, approximateRows: null }).all).toBeNull();
    expect(of(3, {}, { ...accounts, approximateRows: 1_000_000 }).all).toBeNull();
    expect(of(0, { offset: 3 })).toMatchObject({ text: "No more rows", next: null });
  });

  it("goes on after the last row that came when a page stopped at the size limit", () => {
    const cut = pagerOf({ table: big, look: look() }, { rows: 2, truncated: true });
    expect(cut.text).toBe("Rows 1 to 2 of about 1,041");
    expect(cut.next).toMatchObject({ offset: 2 });
    expect(cut.all).toBeNull();
  });

  it("knows a table without a key", () => {
    const columns = accounts.columns.map((column) => ({ ...column, primaryKeyPosition: null }));
    expect(hasStableOrder(accounts)).toBe(true);
    expect(hasStableOrder({ ...accounts, columns })).toBe(false);
  });
});
