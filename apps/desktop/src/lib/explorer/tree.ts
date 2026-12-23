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

/** The rows the tree shows: every schema, and the children of whatever is open. */
export function buildTree(catalog: Catalog | null, open: ReadonlySet<string>): TreeNode[] {
  if (!catalog) return [];
  const out: TreeNode[] = [];
  for (const schema of new Set(catalog.tables.map((table) => table.schema))) {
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
    for (const table of catalog.tables.filter((candidate) => candidate.schema === schema)) {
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
