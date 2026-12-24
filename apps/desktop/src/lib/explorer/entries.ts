import type {
  Catalog,
  CatalogRoutine,
  CatalogSequence,
  CatalogTable,
  CatalogType,
} from "@mirno/contracts";
import { tableKey } from "../sql";
import { routineId, sequenceId, tableId, typeId } from "./tree";

/** One thing the Structure tab can describe. */
export type Entry = { id: string; name: string } & (
  | { kind: "table"; table: CatalogTable }
  | { kind: "routine"; routine: CatalogRoutine }
  | { kind: "type"; type: CatalogType }
  | { kind: "sequence"; sequence: CatalogSequence }
);

export interface EntryGroup {
  label: string;
  entries: Entry[];
}

/** Everything in an index, grouped by what it is. A group without entries is left out. */
export function entryGroups(catalog: Catalog | null): EntryGroup[] {
  if (!catalog) return [];
  const { routines, types, sequences } = catalog.objects;
  const all = [catalog.tables, routines, types, sequences].flat();
  const oneSchema = new Set(all.map((item) => item.schema)).size < 2;
  const nameOf = (item: { schema: string; name: string }) =>
    oneSchema ? item.name : tableKey(item);
  const tables = catalog.tables.map((table): Entry => ({
    id: tableId(table),
    name: nameOf(table),
    kind: "table",
    table,
  }));
  const isTable = (entry: Entry) => entry.kind === "table" && entry.table.kind === "table";
  const groups: EntryGroup[] = [
    { label: "Tables", entries: tables.filter(isTable) },
    { label: "Views and others", entries: tables.filter((entry) => !isTable(entry)) },
    {
      label: "Functions",
      entries: routines.map((routine) => ({
        id: routineId(routine),
        name: `${nameOf(routine)}(${routine.arguments})`,
        kind: "routine",
        routine,
      })),
    },
    {
      label: "Types",
      entries: types.map((type) => ({ id: typeId(type), name: nameOf(type), kind: "type", type })),
    },
    {
      label: "Sequences",
      entries: sequences.map((sequence) => ({
        id: sequenceId(sequence),
        name: nameOf(sequence),
        kind: "sequence",
        sequence,
      })),
    },
  ];
  return groups.filter((group) => group.entries.length > 0);
}
