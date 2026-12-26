import { defaults, type CatalogTable } from "@mirno/contracts";
import { relations } from "../explorer/relations";
import { tableKey } from "../sql";
import { neighbours } from "./choose";

/**
 * The areas of a database: tables that belong together, for a map that is too large to draw.
 * Foreign keys decide first. A table without any goes by the first word of its name.
 */

/** Stands for the tables that are in no other area. No table has this key. */
export const REST = "";
const REST_LABEL = "Other tables";
/** An area of names alone needs this many tables with the same first word. */
const ALIKE_MIN = 2;

export interface Area {
  /** The key of the table that stands for it, or `REST`. */
  key: string;
  /** What it is called until somebody names it. */
  label: string;
  /** The best connected first. */
  tables: readonly CatalogTable[];
  /** The rows of its tables as far as they are known, or null when none are. */
  rows: number | null;
}

/** Foreign keys that lead from one area to another, in either direction. */
export interface AreaLink {
  between: readonly [string, string];
  keys: number;
}

export interface Overview {
  areas: readonly Area[];
  links: readonly AreaLink[];
}

const byText = (a: string, b: string): number => (a < b ? -1 : a > b ? 1 : 0);

function push<K, V>(map: Map<K, V[]>, key: K, value: V): void {
  const list = map.get(key);
  if (list) list.push(value);
  else map.set(key, [value]);
}

/** The words of a name, however it separates them. */
const wordsOf = (name: string): string[] =>
  name
    .replace(/(\p{Ll}|\p{N})(\p{Lu})/gu, "$1 $2")
    .split(/[^\p{L}\p{N}]+/u)
    .filter((word) => word !== "");

/** A word as it is compared: "Orders" and "order" are one. */
function stem(word: string): string {
  const lower = word.toLowerCase();
  return /[^s]s$/.test(lower) && lower.length > 3 ? lower.slice(0, -1) : lower;
}

/** The first word of each name. One that most tables start with says nothing and is passed over. */
function firstWords(tables: readonly CatalogTable[]): string[] {
  const words = tables.map((table) => wordsOf(table.name));
  for (;;) {
    const counts = new Map<string, number>();
    for (const [first] of words) {
      if (first !== undefined) counts.set(stem(first), (counts.get(stem(first)) ?? 0) + 1);
    }
    const common = [...counts].find(([, count]) => count * 2 > tables.length)?.[0];
    let dropped = false;
    for (const list of words) {
      if (common === undefined || list.length < 2 || stem(list[0] ?? "") !== common) continue;
      list.shift();
      dropped = true;
    }
    if (!dropped) return words.map((list) => list[0] ?? "");
  }
}

/**
 * Joins tables into groups that have more foreign keys among themselves than their number of keys
 * would make likely. So a table that everything points at does not pull everything together. This
 * is the greedy search for modularity by Clauset, Newman and Moore.
 */
function communities(next: ReadonlyMap<string, ReadonlySet<string>>): string[][] {
  const keys = [...next.keys()].sort(byText);
  const at = new Map(keys.map((key, index) => [key, index]));
  const members = keys.map((key) => [key]);
  const ends = keys.map((key) => next.get(key)?.size ?? 0);
  const total = ends.reduce((sum, count) => sum + count, 0);
  /** For each group the lines to every other group. */
  const lines = keys.map(
    (key) => new Map([...(next.get(key) ?? [])].map((other) => [at.get(other) ?? -1, 1])),
  );
  for (;;) {
    let best = { gain: 0, a: -1, b: -1 };
    for (const [a, to] of lines.entries()) {
      for (const [b, count] of to) {
        if (b <= a) continue;
        const gain = count - ((ends[a] ?? 0) * (ends[b] ?? 0)) / total;
        const earlier = a < best.a || (a === best.a && b < best.b);
        if (gain > best.gain || (gain === best.gain && gain > 0 && earlier)) best = { gain, a, b };
      }
    }
    const { a, b } = best;
    const [into, from] = [lines[a], lines[b]];
    if (!into || !from) return members.filter((group) => group.length > 0);
    for (const [other, count] of from) {
      if (other === a) continue;
      into.set(other, (into.get(other) ?? 0) + count);
      lines[other]?.set(a, into.get(other) ?? 0);
      lines[other]?.delete(b);
    }
    into.delete(b);
    from.clear();
    members[a]?.push(...(members[b] ?? []));
    members[b] = [];
    ends[a] = (ends[a] ?? 0) + (ends[b] ?? 0);
  }
}

const rowsOf = (tables: readonly CatalogTable[]): number | null =>
  tables.reduce<number | null>(
    (sum, { approximateRows: rows }) => (rows === null ? sum : (sum ?? 0) + rows),
    null,
  );

/** Puts tables into at most `most` areas. The smallest go together when there are more. */
export function areasOf(given: readonly CatalogTable[], most: number): Overview {
  const tables = [...given].sort((a, b) => byText(tableKey(a), tableKey(b)));
  const byKey = new Map(tables.map((table) => [tableKey(table), table]));
  const all = relations(tables);
  const next = neighbours(all);
  const pointedAt = new Map<CatalogTable, number>();
  for (const { to } of all) pointedAt.set(to, (pointedAt.get(to) ?? 0) + 1);
  const first = firstWords(tables);
  const wordOf = new Map(tables.map((table, at) => [table, first[at] ?? ""]));

  const groups = communities(next).map((keys) =>
    keys.flatMap((key) => {
      const table = byKey.get(key);
      return table ? [table] : [];
    }),
  );
  /** How often each word starts a name in each group of foreign keys. */
  const known = new Map<string, Map<CatalogTable[], number>>();
  for (const group of groups) {
    for (const table of group) {
      const word = stem(wordOf.get(table) ?? "");
      const counts = known.get(word) ?? new Map<CatalogTable[], number>();
      known.set(word, counts.set(group, (counts.get(group) ?? 0) + 1));
    }
  }
  const alike = new Map<string, CatalogTable[]>();
  for (const table of tables) {
    if (next.has(tableKey(table))) continue;
    const word = stem(wordOf.get(table) ?? "");
    const [home, count] = [...(known.get(word) ?? [])].reduce<[CatalogTable[] | null, number]>(
      (best, entry) => (entry[1] > best[1] ? entry : best),
      [null, 0],
    );
    if (home && count >= ALIKE_MIN) home.push(table);
    else push(alike, word, table);
  }

  const area = (own: readonly CatalogTable[], label?: string): Area => {
    const inside = new Set(own.map(tableKey));
    const degree = new Map(
      own.map((table) => [
        table,
        [...(next.get(tableKey(table)) ?? [])].filter((key) => inside.has(key)).length,
      ]),
    );
    const sorted = [...own].sort(
      (a, b) =>
        (degree.get(b) ?? 0) - (degree.get(a) ?? 0) ||
        (pointedAt.get(b) ?? 0) - (pointedAt.get(a) ?? 0) ||
        byText(tableKey(a), tableKey(b)),
    );
    const lead = sorted[0];
    return {
      key: lead ? tableKey(lead) : REST,
      label: label ?? lead?.name ?? REST_LABEL,
      tables: sorted,
      rows: rowsOf(sorted),
    };
  };
  const found = [
    ...groups.map((group) => area(group)),
    ...[...alike.values()]
      .filter((group) => group.length >= ALIKE_MIN)
      .map((group) => area(group, group[0] && wordOf.get(group[0]))),
  ].sort(
    (a, b) =>
      b.tables.length - a.tables.length || (b.rows ?? 0) - (a.rows ?? 0) || byText(a.key, b.key),
  );
  const single = [...alike.values()].filter((group) => group.length < ALIKE_MIN).flat();
  const kept = found.length + (single.length > 0 ? 1 : 0) > most ? found.slice(0, most - 1) : found;
  const rest = [...found.slice(kept.length).flatMap((one) => one.tables), ...single];

  const labels = kept.map((one) => one.label);
  const areas = kept.map((one) =>
    labels.indexOf(one.label) === labels.lastIndexOf(one.label) ? one : { ...one, label: one.key },
  );
  if (rest.length > 0) areas.push({ ...area(rest), key: REST, label: REST_LABEL });

  const home = new Map(areas.flatMap((one) => one.tables.map((table) => [table, one.key])));
  const links = new Map<string, AreaLink>();
  for (const { from, to } of all) {
    const between = [home.get(from) ?? REST, home.get(to) ?? REST].sort(byText);
    const [a = REST, b = REST] = between;
    if (a === b) continue;
    const id = JSON.stringify(between);
    links.set(id, { between: [a, b], keys: (links.get(id)?.keys ?? 0) + 1 });
  }
  return { areas, links: [...links.values()] };
}

const whole = new WeakMap<readonly CatalogTable[], Overview | null>();

/**
 * The areas of a whole database, or null for one that is small enough to be seen by table. The map,
 * the Explorer and the conversation ask for the same ones, so they are worked out once.
 */
export function areasOfDatabase(tables: readonly CatalogTable[]): Overview | null {
  const { fromTables, most } = defaults.map.areas;
  if (tables.length < fromTables) return null;
  let known = whole.get(tables);
  if (known === undefined) {
    const found = areasOf(tables, most);
    known = found.areas.length > 1 ? found : null;
    whole.set(tables, known);
  }
  return known;
}
