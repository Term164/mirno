import type { CatalogForeignKey, CatalogTable, RelationKind } from "@mirno/contracts";
import { tableKey } from "../sql";

/** What a person calls each kind of relation. */
export const RELATION_LABELS: Record<RelationKind, string> = {
  table: "table",
  view: "view",
  materializedView: "materialized view",
  foreignTable: "foreign table",
  virtual: "virtual table",
};

/** Whether the database keeps a query for it that can be read. */
export const isView = (table: Pick<CatalogTable, "kind">): boolean =>
  table.kind === "view" || table.kind === "materializedView";

/**
 * The table a foreign key points at. A definition names one of another schema as `schema.table`,
 * and SQLite and MySQL may spell it in another case. Null when it is not in the index.
 */
export function referencedTable(
  tables: readonly CatalogTable[],
  from: Pick<CatalogTable, "schema">,
  key: Pick<CatalogForeignKey, "referencedTable">,
): CatalogTable | null {
  const named = key.referencedTable;
  const nameOf = (table: CatalogTable) =>
    table.schema === from.schema ? table.name : tableKey(table);
  return (
    tables.find((table) => nameOf(table) === named) ??
    tables.find((table) => nameOf(table).toLowerCase() === named.toLowerCase()) ??
    null
  );
}

/** A foreign key between two tables of the index. */
export interface Relation {
  from: CatalogTable;
  to: CatalogTable;
  key: CatalogForeignKey;
}

/** Every foreign key whose two tables are both in the list. */
export function relations(tables: readonly CatalogTable[]): Relation[] {
  return tables.flatMap((from) =>
    from.foreignKeys.flatMap((key) => {
      const to = referencedTable(tables, from, key);
      return to ? [{ from, to, key }] : [];
    }),
  );
}

/** The foreign keys of other tables, and of the table itself, that point at it. */
export const incoming = (tables: readonly CatalogTable[], to: CatalogTable): Relation[] =>
  relations(tables).filter((relation) => relation.to === to);
