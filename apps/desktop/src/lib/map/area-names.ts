import type { AreaName, TableRef } from "@mirno/contracts";
import { tableKey } from "../sql";
import { REST, type Area, type Overview } from "./areas";

/**
 * What a person calls the areas. A name is kept with a table of its area, because areas are worked
 * out anew each time and another table may stand for one after the database changed.
 */

type Named = Pick<Area, "key"> & { tables: readonly TableRef[] };

/** The names that were given for tables of this area, first the one of the table it is known by. */
function namesIn(area: Named, names: readonly AreaName[]): AreaName[] {
  if (area.key === REST) return [];
  const held = new Set(area.tables.map(tableKey));
  const own = names.filter(({ table }) => held.has(tableKey(table)));
  const lead = ({ table }: AreaName) => Number(tableKey(table) === area.key);
  return own.sort((a, b) => lead(b) - lead(a));
}

/** What a person calls the area, or null. */
export const nameOf = (area: Named, names: readonly AreaName[]): string | null =>
  namesIn(area, names)[0]?.name ?? null;

export const withNames = (overview: Overview, names: readonly AreaName[]): Overview => ({
  ...overview,
  areas: overview.areas.map((area) => ({ ...area, label: nameOf(area, names) ?? area.label })),
});

/**
 * What to keep so that the area has this name. An empty one, or the one it has by itself, brings
 * that one back. `area` is as it was worked out, with its own label.
 */
export function naming(area: Area, names: readonly AreaName[], text: string): AreaName[] {
  const lead = area.tables.find((table) => tableKey(table) === area.key);
  if (!lead) return [];
  const name = text.trim();
  const older = namesIn(area, names).filter(({ table }) => tableKey(table) !== area.key);
  return [
    ...older.map(({ table }) => ({ table, name: "" })),
    {
      table: { schema: lead.schema, name: lead.name },
      name: name === area.label ? "" : name,
    },
  ];
}

/** An agent's names for these areas. One that an area has by itself is left out. */
export const suggestedFor = (areas: readonly Area[], given: readonly AreaName[]): AreaName[] =>
  areas
    .flatMap((area) => naming(area, [], nameOf(area, given) ?? ""))
    .filter(({ name }) => name !== "");

const entries = (names: readonly AreaName[]): string =>
  JSON.stringify(names.map(({ table, name }) => [tableKey(table), name]).sort());

export const sameNames = (a: readonly AreaName[], b: readonly AreaName[]): boolean =>
  entries(a) === entries(b);
