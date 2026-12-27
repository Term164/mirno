import type { CatalogTable, Cell, ResultColumn } from "@mirno/contracts";
import { defaults } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { lumenTables } from "../testing/lumen";
import { labelOf, previewOf } from "./label";
import { canBeFollowed, leadsNowhere, linksOf, readFirst } from "./links";

const tables = lumenTables();
const named = (name: string, from: readonly CatalogTable[] = tables): CatalogTable =>
  from.find((table) => table.name === name)!;
const text = (v: string): Cell => ({ t: "text", v, truncated: false, bytes: v.length });
const int = (v: number): Cell => ({ t: "int", v: String(v) });
const columns = (...names: string[]): ResultColumn[] =>
  names.map((name) => ({ id: name, name, type: "text", databaseType: "TEXT" }));

/** The accounts, with a table that points at them through a column with or without an index. */
function withNotes(change: Partial<CatalogTable>): CatalogTable[] {
  const notes: CatalogTable = {
    ...named("events"),
    name: "notes",
    indexes: [],
    approximateRows: defaults.row.smallTableRows + 1,
    ...change,
  };
  return [named("accounts"), notes];
}
const pointing = (list: CatalogTable[]) => linksOf(list, named("accounts", list)).pointsHere;

describe("the links of a table", () => {
  it("has the tables it points at and the ones that point at it", () => {
    const { belongsTo } = linksOf(tables, named("events"));
    expect(belongsTo.map(({ other, link }) => [other.name, link.columns])).toEqual([
      ["accounts", ["account_id"]],
    ]);
    const { pointsHere } = linksOf(tables, named("accounts"));
    expect(pointsHere.map(({ other }) => other.name)).toEqual(
      expect.arrayContaining(["events", "memberships"]),
    );
    expect(pointsHere[0]!.link.pointsAt.name).toBe("accounts");
    expect(new Set(pointsHere.map(({ id }) => id)).size).toBe(pointsHere.length);
  });

  it("has a table that points at itself on both sides", () => {
    const own = { columns: ["parent"], referencedTable: "events", referencedColumns: ["id"] };
    const list = [{ ...named("events"), foreignKeys: [own] }];
    const links = linksOf(list, list[0]!);
    expect(links.belongsTo).toHaveLength(1);
    expect(links.pointsHere).toHaveLength(1);
    expect(links.belongsTo[0]!.id).not.toBe(links.pointsHere[0]!.id);
  });

  it("reads through an index, the start of the key, or a small table by itself", () => {
    const index = (...names: string[]) => ({ name: "i", columns: names, unique: false });
    expect(pointing(withNotes({}))[0]!.slow).toMatch(/account_id has no index/);
    expect(pointing(withNotes({ indexes: [index("kind", "account_id")] }))[0]!.slow).not.toBeNull();
    expect(pointing(withNotes({ indexes: [index("account_id", "kind")] }))[0]!.slow).toBeNull();
    expect(pointing(withNotes({ approximateRows: 10 }))[0]!.slow).toBeNull();
    expect(pointing(withNotes({ approximateRows: null }))[0]!.slow).not.toBeNull();
  });

  it("reads only so many tables by itself, what a row belongs to before the others", () => {
    const many = Array.from({ length: defaults.row.tablesRead + 3 }, (_, at) => ({
      ...named("events"),
      name: `notes_${at}`,
      approximateRows: 10,
    }));
    const list = [named("accounts"), ...many];
    expect(readFirst(linksOf(list, list[0]!))).toHaveLength(defaults.row.tablesRead);
    const [first] = readFirst(linksOf(tables, named("events")));
    expect(first!.link.side).toBe("belongsTo");
  });

  it("lead nowhere from an empty or a restricted column, and say so", () => {
    const [link] = linksOf(tables, named("events")).belongsTo;
    const says = (cell: Cell, table = named("events")) =>
      leadsNowhere(link!, table, columns("id", "account_id"), [int(1), cell]);
    expect(says(int(100))).toBeNull();
    expect(says({ t: "null" })).toEqual({ kind: "empty", columns: ["account_id"] });
    const hidden = named("events").columns.map((one) => ({ ...one, restricted: true }));
    expect(says(int(100), { ...named("events"), columns: hidden })?.kind).toBe("restricted");
  });

  it("can only go to rows that a key tells apart", () => {
    expect(canBeFollowed(named("accounts"))).toBe(true);
    expect(canBeFollowed(named("signup_comparison"))).toBe(false);
    const hidden = named("accounts").columns.map((one) => ({ ...one, restricted: true }));
    expect(canBeFollowed({ ...named("accounts"), columns: hidden })).toBe(false);
  });
});

describe("the name of a row", () => {
  const accounts = named("accounts");
  const shown = columns("id", "status", "email", "display_name", "recovery_code");

  it("is its key, and what people call it", () => {
    const cells = [int(7), text("active"), text("a@b.test"), text("Ana"), text("[restricted]")];
    expect(labelOf(accounts, shown, cells)).toEqual({ key: "7", name: "Ana" });
  });

  it("takes the next column that says something, and never a restricted one", () => {
    const cells = [int(7), text("active"), text("a@b.test"), { t: "null" } as const, text("x")];
    expect(labelOf(accounts, shown, cells).name).toBe("a@b.test");
    expect(labelOf(accounts, columns("id"), [int(7)]).name).toBeNull();
  });

  it("previews a few other values, without empty ones and what is said already", () => {
    const cells = [int(7), text("active"), text("a@b.test"), text("Ana"), text("secret")];
    expect(previewOf(accounts, shown, cells, [])).toEqual(["active", "a@b.test"]);
    expect(previewOf(accounts, shown, cells, ["status"])).toEqual(["a@b.test"]);
    const event = columns("id", "account_id", "kind");
    expect(previewOf(named("events"), event, [int(1), int(100), text("login")], [])).toEqual([
      "login",
    ]);
  });
});
