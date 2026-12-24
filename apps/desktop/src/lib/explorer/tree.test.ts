import type { Catalog, CatalogTable } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import {
  buildTree,
  filterTables,
  firstSchemaId,
  openWith,
  schemaId,
  tableId,
  treeKey,
} from "./tree";

function table(schema: string, name: string, extra: Partial<CatalogTable> = {}): CatalogTable {
  return {
    schema,
    name,
    kind: "table",
    approximateRows: 1200,
    columns: [
      {
        name: "id",
        databaseType: "bigint",
        nullable: false,
        primaryKeyPosition: 1,
        restricted: false,
        generated: false,
      },
      {
        name: "email",
        databaseType: "text",
        nullable: true,
        primaryKeyPosition: null,
        restricted: true,
        generated: false,
      },
    ],
    indexes: [{ name: "users_pkey", columns: ["id"], unique: true }],
    foreignKeys: [{ columns: ["org_id"], referencedTable: "orgs", referencedColumns: ["id"] }],
    ...extra,
  } as CatalogTable;
}

const users = table("public", "users");
const catalog = {
  tables: [users, table("public", "view_1", { kind: "view" }), table("audit", "log")],
} as Catalog;

describe("buildTree", () => {
  it("is empty without a catalog", () => {
    expect(buildTree(null, new Set())).toEqual([]);
  });

  it("lists each schema once, closed", () => {
    const nodes = buildTree(catalog, new Set());
    expect(nodes.map((n) => n.label)).toEqual(["public", "audit"]);
    expect(nodes.every((n) => n.level === 1 && n.expandable)).toBe(true);
  });

  it("shows the tables of an open schema with their detail", () => {
    const nodes = buildTree(catalog, new Set([schemaId("public")]));
    expect(nodes.map((n) => [n.label, n.detail])).toEqual([
      ["public", ""],
      ["users", "~1,200"],
      ["view_1", "view"],
      ["audit", ""],
    ]);
  });

  it("shows columns, indexes and keys of an open table", () => {
    const nodes = buildTree(catalog, new Set([schemaId("public"), tableId(users)]));
    const children = nodes.filter((n) => n.level === 3);
    expect(children.map((n) => n.kind)).toEqual(["column", "column", "index", "fk"]);
    expect(children[0]?.badges).toEqual(["key"]);
    expect(children[0]?.detail).toBe("bigint · not null");
    expect(children[1]?.badges).toEqual(["restricted"]);
    expect(children[2]?.detail).toBe("(id) unique");
    expect(children[3]?.label).toBe("org_id → orgs");
  });
});

describe("the filter", () => {
  it("keeps tables by their name or by the name of a column, whatever the case", () => {
    expect(filterTables(catalog, "  LOG ").map((t) => t.name)).toEqual(["log"]);
    expect(filterTables(catalog, "email").map((t) => t.name)).toEqual(["users", "view_1", "log"]);
    expect(filterTables(catalog, "")).toHaveLength(3);
    expect(filterTables(catalog, "nothing")).toEqual([]);
    expect(filterTables(null, "a")).toEqual([]);
  });

  it("opens the schemas of what it found and lists nothing else", () => {
    const open = openWith(catalog, new Set(), "log");
    expect([...open]).toEqual([schemaId("audit")]);
    expect(buildTree(catalog, open, "log").map((n) => n.label)).toEqual(["audit", "log"]);
  });

  it("leaves what is open alone without a filter", () => {
    const open = new Set([schemaId("public")]);
    expect(openWith(catalog, open, " ")).toBe(open);
  });
});

describe("firstSchemaId", () => {
  it("names the schema of the first table", () => {
    expect(firstSchemaId(catalog)).toBe("s:public");
    expect(firstSchemaId(null)).toBeNull();
    expect(firstSchemaId({ tables: [] } as unknown as Catalog)).toBeNull();
  });
});

describe("treeKey", () => {
  const open = new Set([schemaId("public")]);
  const nodes = buildTree(catalog, open);

  it("moves with the arrow keys and stops at the ends", () => {
    expect(treeKey(nodes, 0, "ArrowDown", open)).toEqual({ kind: "focus", id: nodes[1]!.id });
    expect(treeKey(nodes, 1, "ArrowUp", open)).toEqual({ kind: "focus", id: nodes[0]!.id });
    expect(treeKey(nodes, 0, "ArrowUp", open)).toEqual({ kind: "none" });
    expect(treeKey(nodes, nodes.length - 1, "ArrowDown", open)).toEqual({ kind: "none" });
  });

  it("jumps to the first and last row", () => {
    expect(treeKey(nodes, 2, "Home", open)).toEqual({ kind: "focus", id: nodes[0]!.id });
    expect(treeKey(nodes, 0, "End", open)).toEqual({ kind: "focus", id: nodes.at(-1)!.id });
  });

  it("opens a closed row on ArrowRight and enters an open one", () => {
    expect(treeKey(nodes, 1, "ArrowRight", open)).toEqual({ kind: "toggle", id: nodes[1]!.id });
    expect(treeKey(nodes, 0, "ArrowRight", open)).toEqual({ kind: "focus", id: nodes[1]!.id });
  });

  it("closes an open row on ArrowLeft and otherwise goes to the parent", () => {
    expect(treeKey(nodes, 0, "ArrowLeft", open)).toEqual({ kind: "toggle", id: nodes[0]!.id });
    expect(treeKey(nodes, 1, "ArrowLeft", open)).toEqual({ kind: "focus", id: nodes[0]!.id });
  });

  it("does nothing on ArrowRight for a row with no children", () => {
    const deep = new Set([schemaId("public"), tableId(users)]);
    const all = buildTree(catalog, deep);
    const column = all.findIndex((n) => n.kind === "column");
    expect(treeKey(all, column, "ArrowRight", deep)).toEqual({ kind: "none" });
  });

  it("activates on Enter and Space and ignores other keys", () => {
    expect(treeKey(nodes, 1, "Enter", open)).toEqual({ kind: "activate", node: nodes[1] });
    expect(treeKey(nodes, 1, " ", open)).toEqual({ kind: "activate", node: nodes[1] });
    expect(treeKey(nodes, 1, "a", open)).toEqual({ kind: "none" });
    expect(treeKey(nodes, 99, "Enter", open)).toEqual({ kind: "none" });
  });
});
