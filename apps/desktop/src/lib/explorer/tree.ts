import type { Catalog, CatalogTable } from "@mirno/contracts";
import { formatCount, nextIndex } from "@mirno/views/plain";

export type NodeKind = "schema" | "table" | "column" | "index" | "fk";

export interface TreeNode {
  id: string;
  level: number;
  kind: NodeKind;
  label: string;
  detail: string;
  expandable: boolean;
  table?: CatalogTable;
  badges: string[];
}

export const schemaId = (schema: string): string => `s:${schema}`;
export const tableId = (table: CatalogTable): string => `t:${table.schema}.${table.name}`;

function tableDetail(table: CatalogTable): string {
  if (table.kind !== "table") return table.kind;
  return table.approximateRows !== null ? `~${formatCount(table.approximateRows)}` : "";
}

function tableChildren(table: CatalogTable, parent: string): TreeNode[] {
  const columns = table.columns.map((column): TreeNode => {
    const badges: string[] = [];
    if (column.primaryKeyPosition !== null) badges.push("key");
    if (column.restricted) badges.push("restricted");
    if (column.generated) badges.push("generated");
    return {
      id: `${parent}.c.${column.name}`,
      level: 3,
      kind: "column",
      label: column.name,
      detail: `${column.databaseType}${column.nullable ? "" : " · not null"}`,
      expandable: false,
      badges,
    };
  });
  const indexes = table.indexes.map((index): TreeNode => ({
    id: `${parent}.i.${index.name}`,
    level: 3,
    kind: "index",
    label: index.name,
    detail: `(${index.columns.join(", ")})${index.unique ? " unique" : ""}`,
    expandable: false,
    badges: [],
  }));
  const foreignKeys = table.foreignKeys.map((fk): TreeNode => ({
    id: `${parent}.f.${fk.columns.join(",")}`,
    level: 3,
    kind: "fk",
    label: `${fk.columns.join(", ")} → ${fk.referencedTable}`,
    detail: `(${fk.referencedColumns.join(", ")})`,
    expandable: false,
    badges: [],
  }));
  return [...columns, ...indexes, ...foreignKeys];
}

/** Whether a table is kept by the filter: its own name, or the name of one of its columns. */
function matches(table: CatalogTable, needle: string): boolean {
  if (table.name.toLowerCase().includes(needle)) return true;
  return table.columns.some((column) => column.name.toLowerCase().includes(needle));
}

/** The tables the filter keeps. An empty filter keeps them all. */
export function filterTables(catalog: Catalog | null, filter: string): CatalogTable[] {
  const needle = filter.trim().toLowerCase();
  const tables = catalog?.tables ?? [];
  return needle === "" ? [...tables] : tables.filter((table) => matches(table, needle));
}

/**
 * What counts as open. With a filter every schema is, so that nothing found stays hidden behind a
 * closed one.
 */
export function openWith(
  catalog: Catalog | null,
  open: ReadonlySet<string>,
  filter: string,
): ReadonlySet<string> {
  if (filter.trim() === "") return open;
  return new Set([
    ...open,
    ...filterTables(catalog, filter).map((table) => schemaId(table.schema)),
  ]);
}

/**
 * The rows the tree shows: every schema, and the children of whatever is open. With a filter only
 * the tables it keeps are listed.
 */
export function buildTree(
  catalog: Catalog | null,
  open: ReadonlySet<string>,
  filter = "",
): TreeNode[] {
  if (!catalog) return [];
  const tables = filterTables(catalog, filter);
  const out: TreeNode[] = [];
  for (const schema of new Set(tables.map((table) => table.schema))) {
    const sid = schemaId(schema);
    out.push({
      id: sid,
      level: 1,
      kind: "schema",
      label: schema,
      detail: "",
      expandable: true,
      badges: [],
    });
    if (!open.has(sid)) continue;
    for (const table of tables.filter((candidate) => candidate.schema === schema)) {
      const tid = tableId(table);
      out.push({
        id: tid,
        level: 2,
        kind: "table",
        label: table.name,
        detail: tableDetail(table),
        expandable: true,
        table,
        badges: [],
      });
      if (open.has(tid)) out.push(...tableChildren(table, tid));
    }
  }
  return out;
}

/** The schema to open when the catalog first arrives. */
export function firstSchemaId(catalog: Catalog | null): string | null {
  const first = catalog?.tables[0]?.schema;
  return first === undefined ? null : schemaId(first);
}

export type TreeAction =
  | { kind: "focus"; id: string }
  | { kind: "toggle"; id: string }
  | { kind: "activate"; node: TreeNode }
  | { kind: "none" };

const NONE: TreeAction = { kind: "none" };

/** What a key does on the row at `index`. The caller decides how to carry it out. */
export function treeKey(
  nodes: readonly TreeNode[],
  index: number,
  key: string,
  open: ReadonlySet<string>,
): TreeAction {
  const node = nodes[index];
  if (!node) return NONE;
  const focus = (target: TreeNode | undefined): TreeAction =>
    target ? { kind: "focus", id: target.id } : NONE;
  switch (key) {
    case "ArrowDown":
    case "ArrowUp":
    case "Home":
    case "End": {
      const target = nextIndex(index, key, { count: nodes.length, axis: "vertical" });
      return target === null || target === index ? NONE : focus(nodes[target]);
    }
    case "ArrowRight": {
      if (node.expandable && !open.has(node.id)) return { kind: "toggle", id: node.id };
      const next = nodes[index + 1];
      return next && next.level === node.level + 1 ? focus(next) : NONE;
    }
    case "ArrowLeft": {
      if (node.expandable && open.has(node.id)) return { kind: "toggle", id: node.id };
      return focus(
        nodes.slice(0, index).findLast((candidate) => candidate.level === node.level - 1),
      );
    }
    case "Enter":
    case " ":
      return { kind: "activate", node };
    default:
      return NONE;
  }
}
