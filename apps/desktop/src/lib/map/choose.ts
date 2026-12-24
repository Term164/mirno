import type { CatalogTable } from "@mirno/contracts";
import { relations, type Relation } from "../explorer/relations";
import { tableKey } from "../sql";

/** The tables next to each table, by key. */
export function neighbours(all: readonly Relation[]): ReadonlyMap<string, ReadonlySet<string>> {
  const found = new Map<string, Set<string>>();
  const add = (here: string, there: string) => {
    if (here === there) return;
    const set = found.get(here) ?? new Set();
    found.set(here, set.add(there));
  };
  for (const { from, to } of all) {
    add(tableKey(from), tableKey(to));
    add(tableKey(to), tableKey(from));
  }
  return found;
}

export interface Chosen {
  tables: CatalogTable[];
  /** How many there would be without the limit. */
  wanted: number;
}

/**
 * The tables a map holds: the given ones, or the asked ones and those next to them, or all. When
 * there are more than fit, the ones with the most connections stay.
 */
export function chooseTables(
  tables: readonly CatalogTable[],
  asked: readonly string[],
  shown: readonly string[] | null,
  most: number,
): Chosen {
  const next = neighbours(relations(tables));
  const wantedKeys = shown
    ? new Set(shown)
    : new Set(asked.flatMap((key) => [key, ...(next.get(key) ?? [])]));
  const wanted =
    shown === null && asked.length === 0
      ? [...tables]
      : tables.filter((table) => wantedKeys.has(tableKey(table)));
  if (wanted.length <= most) return { tables: wanted, wanted: wanted.length };
  const weight = (table: CatalogTable) =>
    asked.includes(tableKey(table)) ? Infinity : (next.get(tableKey(table))?.size ?? 0);
  const kept = new Set([...wanted].sort((a, b) => weight(b) - weight(a)).slice(0, most));
  return { tables: wanted.filter((table) => kept.has(table)), wanted: wanted.length };
}
