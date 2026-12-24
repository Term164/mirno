import type {
  Catalog,
  CatalogRoutine,
  CatalogSequence,
  CatalogTable,
  CatalogType,
} from "@mirno/contracts";
import { formatCount, nextIndex } from "@mirno/views/plain";
import { RELATION_LABELS, incoming } from "./relations";

export type NodeKind =
  | "schema"
  | "table"
  | "column"
  | "index"
  | "fk"
  | "incoming"
  | "check"
  | "trigger"
  | "group"
  | "routine"
  | "type"
  | "sequence";

export interface TreeNode {
  id: string;
  level: number;
  kind: NodeKind;
  label: string;
  detail: string;
  expandable: boolean;
  table?: CatalogTable;
  /** The entry of the Structure tab that says more about it. */
  opens?: string;
  badges: string[];
}

export const schemaId = (schema: string): string => `s:${schema}`;
export const tableId = (table: Pick<CatalogTable, "schema" | "name">): string =>
  `t:${table.schema}.${table.name}`;
/** Functions of one name differ only in their arguments. */
export const routineId = (routine: CatalogRoutine): string =>
  `r:${routine.schema}.${routine.name}(${routine.arguments})`;
export const typeId = (type: CatalogType): string => `y:${type.schema}.${type.name}`;
export const sequenceId = (sequence: CatalogSequence): string =>
  `q:${sequence.schema}.${sequence.name}`;

function tableDetail(table: CatalogTable): string {
  if (table.kind !== "table") return RELATION_LABELS[table.kind];
  return table.approximateRows !== null ? `~${formatCount(table.approximateRows)}` : "";
}

function tableChildren(
  table: CatalogTable,
  tables: readonly CatalogTable[],
  parent: string,
): TreeNode[] {
  const leaf = { level: 3, expandable: false, badges: [] as string[], opens: parent };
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
    ...leaf,
    id: `${parent}.i.${index.name}`,
    kind: "index",
    label: index.name,
    detail: `(${index.columns.join(", ")})${index.unique ? " unique" : ""}`,
  }));
  const foreignKeys = table.foreignKeys.map((fk, at): TreeNode => ({
    ...leaf,
    id: `${parent}.f.${at}`,
    kind: "fk",
    label: `${fk.columns.join(", ")} → ${fk.referencedTable}`,
    detail: `(${fk.referencedColumns.join(", ")})`,
  }));
  const pointing = incoming(tables, table).map(({ from, key }, at): TreeNode => ({
    ...leaf,
    id: `${parent}.n.${at}`,
    kind: "incoming",
    label: `${from.schema === table.schema ? from.name : `${from.schema}.${from.name}`} → ${key.referencedColumns.join(", ")}`,
    detail: `(${key.columns.join(", ")})`,
    opens: tableId(from),
  }));
  const checks = table.checks.map((check, at): TreeNode => ({
    ...leaf,
    id: `${parent}.k.${at}`,
    kind: "check",
    label: check.name ?? check.condition,
    detail: "check",
  }));
  const triggers = table.triggers.map((trigger): TreeNode => ({
    ...leaf,
    id: `${parent}.g.${trigger}`,
    kind: "trigger",
    label: trigger,
    detail: "trigger",
  }));
  return [...columns, ...indexes, ...foreignKeys, ...pointing, ...checks, ...triggers];
}

/** What the filter leaves of an index. */
export interface Found {
  tables: CatalogTable[];
  routines: CatalogRoutine[];
  types: CatalogType[];
  sequences: CatalogSequence[];
}

const NOTHING: Found = { tables: [], routines: [], types: [], sequences: [] };

export const foundCount = (found: Found): number =>
  found.tables.length + found.routines.length + found.types.length + found.sequences.length;

/**
 * What the filter keeps. A table stays for its own name, or for that of a column, an index or a
 * trigger. An empty filter keeps everything.
 */
export function filterCatalog(catalog: Catalog | null, filter: string): Found {
  if (!catalog) return NOTHING;
  const { routines, types, sequences } = catalog.objects;
  const needle = filter.trim().toLowerCase();
  if (needle === "") return { tables: catalog.tables, routines, types, sequences };
  const hit = (name: string) => name.toLowerCase().includes(needle);
  const named = (item: { name: string }) => hit(item.name);
  return {
    tables: catalog.tables.filter(
      (table) =>
        named(table) ||
        table.columns.some(named) ||
        table.indexes.some(named) ||
        table.triggers.some(hit),
    ),
    routines: routines.filter(named),
    types: types.filter(named),
    sequences: sequences.filter(named),
  };
}

function routineNode(routine: CatalogRoutine): TreeNode {
  const id = routineId(routine);
  return {
    id,
    level: 3,
    kind: "routine",
    label: `${routine.name}(${routine.arguments})`,
    detail: routine.kind === "function" ? (routine.returns ?? "") : routine.kind,
    expandable: false,
    opens: id,
    badges: [],
  };
}

function typeNode(type: CatalogType): TreeNode {
  const id = typeId(type);
  return {
    id,
    level: 3,
    kind: "type",
    label: type.name,
    detail: type.shape.kind === "enum" ? type.shape.values.join(", ") : type.shape.base,
    expandable: false,
    opens: id,
    badges: [],
  };
}

function sequenceNode(sequence: CatalogSequence): TreeNode {
  const id = sequenceId(sequence);
  return {
    id,
    level: 3,
    kind: "sequence",
    label: sequence.name,
    detail: sequence.owner ?? "",
    expandable: false,
    opens: id,
    badges: [],
  };
}

/** The groups below the tables of a schema. One that would be empty is left out. */
function groupsOf(found: Found, schema: string): { node: TreeNode; children: TreeNode[] }[] {
  const mine = (item: { schema: string }) => item.schema === schema;
  const groups: [string, TreeNode[]][] = [
    ["Functions", found.routines.filter(mine).map(routineNode)],
    ["Types", found.types.filter(mine).map(typeNode)],
    ["Sequences", found.sequences.filter(mine).map(sequenceNode)],
  ];
  return groups
    .filter(([, children]) => children.length > 0)
    .map(([label, children]) => ({
      node: {
        id: `${schemaId(schema)}/${label}`,
        level: 2,
        kind: "group",
        label,
        detail: formatCount(children.length),
        expandable: true,
        badges: [],
      },
      children,
    }));
}

/** The schemas of an index, in the order they come in. */
function schemasOf(found: Found): string[] {
  const all = [found.tables, found.routines, found.types, found.sequences].flat();
  return [...new Set(all.map((item) => item.schema))];
}

/**
 * What counts as open. With a filter every schema and group is, so that nothing found stays hidden
 * behind a closed one.
 */
export function openWith(
  catalog: Catalog | null,
  open: ReadonlySet<string>,
  filter: string,
): ReadonlySet<string> {
  if (filter.trim() === "") return open;
  const found = filterCatalog(catalog, filter);
  return new Set([
    ...open,
    ...schemasOf(found).flatMap((schema) => [
      schemaId(schema),
      ...groupsOf(found, schema).map((group) => group.node.id),
    ]),
  ]);
}

/**
 * The rows the tree shows: every schema, and the children of whatever is open. With a filter only
 * what it keeps is listed.
 */
export function buildTree(
  catalog: Catalog | null,
  open: ReadonlySet<string>,
  filter = "",
): TreeNode[] {
  if (!catalog) return [];
  const found = filterCatalog(catalog, filter);
  const out: TreeNode[] = [];
  for (const schema of schemasOf(found)) {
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
    for (const table of found.tables.filter((candidate) => candidate.schema === schema)) {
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
      if (open.has(tid)) out.push(...tableChildren(table, catalog.tables, tid));
    }
    for (const { node, children } of groupsOf(found, schema)) {
      out.push(node);
      if (open.has(node.id)) out.push(...children);
    }
  }
  return out;
}

/** The schema to open when the catalog first arrives. */
export function firstSchemaId(catalog: Catalog | null): string | null {
  const first = catalog ? schemasOf(filterCatalog(catalog, ""))[0] : undefined;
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
