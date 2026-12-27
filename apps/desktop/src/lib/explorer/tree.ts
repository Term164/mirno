import type {
  Catalog,
  CatalogRoutine,
  CatalogSequence,
  CatalogTable,
  CatalogType,
} from "@mirno/contracts";
import { formatCount, nextIndex } from "@mirno/views/plain";
import { REST, type Area } from "../map/areas";
import { tableKey } from "../sql";
import { RELATION_LABELS, incoming } from "./relations";

export type NodeKind =
  | "schema"
  | "area"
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
  area?: ShownArea;
  /** The entry of the Structure tab that says more about it. */
  opens?: string;
  badges: string[];
}

/** An area of a large database, by the name it goes by now. */
export type ShownArea = Pick<Area, "key" | "label" | "tables">;

export const areaId = (area: Pick<Area, "key">): string => `a:${area.key}`;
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
 * What the filter keeps. A table stays for its own name, for that of its area, or for that of a
 * column, an index or a trigger. An empty filter keeps everything.
 */
export function filterCatalog(
  catalog: Catalog | null,
  filter: string,
  areas: readonly ShownArea[] | null = null,
): Found {
  if (!catalog) return NOTHING;
  const { routines, types, sequences } = catalog.objects;
  const needle = filter.trim().toLowerCase();
  if (needle === "") return { tables: catalog.tables, routines, types, sequences };
  const hit = (name: string) => name.toLowerCase().includes(needle);
  const named = (item: { name: string }) => hit(item.name);
  const inArea = new Set(
    (areas ?? [])
      .filter((area) => area.key !== REST && hit(area.label))
      .flatMap((area) => area.tables.map(tableKey)),
  );
  return {
    tables: catalog.tables.filter(
      (table) =>
        named(table) ||
        inArea.has(tableKey(table)) ||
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

/** The areas with what the filter leaves of their tables, by name. The other tables come last. */
function areasIn(
  areas: readonly ShownArea[],
  tables: readonly CatalogTable[],
): { area: ShownArea; tables: CatalogTable[] }[] {
  const last = ({ key }: ShownArea) => Number(key === REST);
  return [...areas]
    .sort((a, b) => last(a) - last(b) || a.label.localeCompare(b.label, "en"))
    .map((area) => {
      const own = new Set(area.tables.map(tableKey));
      return { area, tables: tables.filter((table) => own.has(tableKey(table))) };
    })
    .filter((shown) => shown.tables.length > 0);
}

/**
 * What counts as open. With a filter every area, schema and group is, so that nothing found stays
 * hidden behind a closed one.
 */
export function openWith(
  catalog: Catalog | null,
  open: ReadonlySet<string>,
  filter: string,
  areas: readonly ShownArea[] | null = null,
): ReadonlySet<string> {
  if (filter.trim() === "") return open;
  const found = filterCatalog(catalog, filter, areas);
  return new Set([
    ...open,
    ...(areas ?? []).map(areaId),
    ...schemasOf(found).flatMap((schema) => [
      schemaId(schema),
      ...groupsOf(found, schema).map((group) => group.node.id),
    ]),
  ]);
}

/**
 * The rows the tree shows: every area or schema, and the children of whatever is open. With a filter
 * only what it keeps is listed. An area can hold tables of several schemas, so with areas a schema
 * is there only for what is not a table.
 */
export function buildTree(
  catalog: Catalog | null,
  open: ReadonlySet<string>,
  filter = "",
  areas: readonly ShownArea[] | null = null,
): TreeNode[] {
  if (!catalog) return [];
  const found = filterCatalog(catalog, filter, areas);
  const out: TreeNode[] = [];
  const add = (node: TreeNode, children: () => TreeNode[]) => {
    out.push(node);
    if (open.has(node.id)) out.push(...children());
  };
  const addTable = (table: CatalogTable, label: string) => {
    const id = tableId(table);
    add(
      {
        id,
        level: 2,
        kind: "table",
        label,
        detail: tableDetail(table),
        expandable: true,
        table,
        badges: [],
      },
      () => tableChildren(table, catalog.tables, id),
    );
  };

  const several = new Set(catalog.tables.map((table) => table.schema)).size > 1;
  for (const { area, tables } of areasIn(areas ?? [], found.tables)) {
    const id = areaId(area);
    out.push({
      id,
      level: 1,
      kind: "area",
      label: area.label,
      detail: formatCount(tables.length),
      expandable: true,
      area,
      badges: [],
    });
    if (!open.has(id)) continue;
    for (const table of tables)
      addTable(table, several ? `${table.schema}.${table.name}` : table.name);
  }

  const bySchema = areas ? { ...found, tables: [] } : found;
  for (const schema of schemasOf(bySchema)) {
    const id = schemaId(schema);
    out.push({
      id,
      level: 1,
      kind: "schema",
      label: schema,
      detail: "",
      expandable: true,
      badges: [],
    });
    if (!open.has(id)) continue;
    for (const table of bySchema.tables.filter((candidate) => candidate.schema === schema))
      addTable(table, table.name);
    for (const { node, children } of groupsOf(bySchema, schema)) add(node, () => children);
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
