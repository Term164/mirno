import { defaults, type CatalogTable } from "@mirno/contracts";
import { relations, type Relation } from "../explorer/relations";
import { tableKey } from "../sql";

/**
 * Where the boxes and lines of a map go. A table stands to the right of the ones that point at it,
 * so lines run from left to right as far as they can.
 */

const { boxWidthPx, headerPx, rowPx, boxPaddingPx, gapXPx, gapYPx, marginPx, stackedMax, loopPx } =
  defaults.map;
/** Passes over the columns to bring connected boxes level with each other. */
const SWEEPS = 4;

export interface BoxRow {
  name: string;
  type: string;
  primary: boolean;
  foreign: boolean;
}

export interface MapBox {
  key: string;
  table: CatalogTable;
  x: number;
  y: number;
  width: number;
  height: number;
  /** The columns that connect it or name its rows. */
  rows: BoxRow[];
  /** How many columns are left out. */
  more: number;
}

export interface MapLine {
  id: string;
  from: string;
  to: string;
  path: string;
}

export interface MapLayout {
  width: number;
  height: number;
  boxes: MapBox[];
  lines: MapLine[];
}

type Sized = Omit<MapBox, "x" | "y">;

function sizedBox(table: CatalogTable, all: readonly Relation[]): Sized {
  const foreign = new Set(
    all.filter((relation) => relation.from === table).flatMap((relation) => relation.key.columns),
  );
  const pointedAt = new Set(
    all
      .filter((relation) => relation.to === table)
      .flatMap((relation) => relation.key.referencedColumns),
  );
  const rows = table.columns
    .filter(
      (column) =>
        column.primaryKeyPosition !== null ||
        foreign.has(column.name) ||
        pointedAt.has(column.name),
    )
    .map((column) => ({
      name: column.name,
      type: column.databaseType,
      primary: column.primaryKeyPosition !== null,
      foreign: foreign.has(column.name),
    }));
  const more = table.columns.length - rows.length;
  const lines = rows.length + (more > 0 ? 1 : 0);
  return {
    key: tableKey(table),
    table,
    width: boxWidthPx,
    height: headerPx + lines * rowPx + boxPaddingPx,
    rows,
    more,
  };
}

/** The tables that hang together, starting from the ones asked for, then the best connected. */
function groupsOf(
  boxes: readonly Sized[],
  all: readonly Relation[],
  asked: readonly string[],
): Map<string, number>[] {
  const links = new Map<string, { key: string; step: number }[]>(boxes.map((b) => [b.key, []]));
  for (const { from, to } of all) {
    const [a, b] = [tableKey(from), tableKey(to)];
    if (a === b) continue;
    links.get(a)?.push({ key: b, step: 1 });
    links.get(b)?.push({ key: a, step: -1 });
  }
  const degree = (key: string) => links.get(key)?.length ?? 0;
  const starts = boxes
    .map((box) => box.key)
    .sort((a, b) => Number(asked.includes(b)) - Number(asked.includes(a)) || degree(b) - degree(a));
  const seen = new Set<string>();
  const groups: Map<string, number>[] = [];
  for (const start of starts) {
    if (seen.has(start)) continue;
    const columns = new Map([[start, 0]]);
    // A map keeps the order things were put in, so this walks outwards from the start.
    for (const [key, column] of columns) {
      seen.add(key);
      for (const link of links.get(key) ?? []) {
        if (!columns.has(link.key)) columns.set(link.key, column + link.step);
      }
    }
    groups.push(columns);
  }
  return groups;
}

/** Splits a column that would be very high into several next to each other. */
function stacks(column: Sized[]): Sized[][] {
  const out: Sized[][] = [];
  for (let at = 0; at < column.length; at += stackedMax) {
    out.push(column.slice(at, at + stackedMax));
  }
  return out;
}

const heightOf = (stack: readonly Sized[]): number =>
  stack.reduce((sum, box) => sum + box.height + gapYPx, -gapYPx);

/** Orders the boxes of each column by where the ones they connect to are. */
function ordered(columns: Sized[][], all: readonly Relation[]): Sized[][] {
  const place = new Map<string, number>();
  const note = (column: readonly Sized[]) =>
    column.forEach((box, at) => place.set(box.key, (at + 0.5) / column.length));
  columns.forEach(note);
  for (let sweep = 0; sweep < SWEEPS; sweep += 1) {
    const inTurn = sweep % 2 === 0 ? columns : [...columns].reverse();
    for (const column of inTurn) {
      const wish = new Map(
        column.map((box) => {
          const others = all
            .filter((r) => tableKey(r.from) === box.key || tableKey(r.to) === box.key)
            .map((r) => (tableKey(r.from) === box.key ? tableKey(r.to) : tableKey(r.from)))
            .filter((key) => key !== box.key);
          const sum = others.reduce((total, key) => total + (place.get(key) ?? 0), 0);
          return [box.key, others.length ? sum / others.length : (place.get(box.key) ?? 0)];
        }),
      );
      column.sort((a, b) => (wish.get(a.key) ?? 0) - (wish.get(b.key) ?? 0));
      note(column);
    }
  }
  return columns;
}

const rowY = (box: MapBox, column: string | undefined): number => {
  const at = box.rows.findIndex((row) => row.name.toLowerCase() === column?.toLowerCase());
  return box.y + (at < 0 ? headerPx / 2 : headerPx + (at + 0.5) * rowPx);
};

function pathOf(from: MapBox, to: MapBox, y1: number, y2: number): string {
  const right = (box: MapBox) => box.x + box.width;
  if (to.x >= right(from)) {
    const [x1, x2] = [right(from), to.x];
    const bend = (x2 - x1) / 2;
    return `M${x1} ${y1}C${x1 + bend} ${y1} ${x2 - bend} ${y2} ${x2} ${y2}`;
  }
  if (from.x >= right(to)) {
    const [x1, x2] = [from.x, right(to)];
    const bend = (x1 - x2) / 2;
    return `M${x1} ${y1}C${x1 - bend} ${y1} ${x2 + bend} ${y2} ${x2} ${y2}`;
  }
  // One above the other, or a table that points at itself.
  const [x1, x2] = [right(from), right(to)];
  return `M${x1} ${y1}C${x1 + loopPx} ${y1} ${x2 + loopPx} ${y2} ${x2} ${y2}`;
}

export function layoutMap(tables: readonly CatalogTable[], asked: readonly string[]): MapLayout {
  const all = relations(tables);
  const sized = new Map(tables.map((table) => [tableKey(table), sizedBox(table, all)]));
  const boxes: MapBox[] = [];
  let top = marginPx;
  let width = 0;

  /** Puts stacks of boxes side by side, each in the middle of the height they share. */
  const put = (columns: readonly Sized[][]): void => {
    const height = Math.max(...columns.map(heightOf));
    let x = marginPx;
    for (const column of columns) {
      let y = top + (height - heightOf(column)) / 2;
      for (const box of column) {
        boxes.push({ ...box, x, y });
        y += box.height + gapYPx;
      }
      x += boxWidthPx + gapXPx;
    }
    width = Math.max(width, x - gapXPx);
    top += height + gapYPx * 2;
  };

  const alone: Sized[] = [];
  for (const group of groupsOf([...sized.values()], all, asked)) {
    const byColumn = new Map<number, Sized[]>();
    for (const [key, column] of group) {
      const box = sized.get(key);
      if (box) byColumn.set(column, [...(byColumn.get(column) ?? []), box]);
    }
    if (group.size === 1) alone.push(...[...byColumn.values()].flat());
    else {
      const columns = [...byColumn.keys()]
        .sort((a, b) => a - b)
        .map((column) => byColumn.get(column) ?? []);
      put(ordered(columns, all).flatMap(stacks));
    }
  }
  // Tables without a connection stand below the others, in rows as wide as what is above them.
  const perRow = Math.max(3, Math.floor((width + gapXPx) / (boxWidthPx + gapXPx)));
  for (let at = 0; at < alone.length; at += perRow) {
    put(alone.slice(at, at + perRow).map((box) => [box]));
  }

  const at = new Map(boxes.map((box) => [box.key, box]));
  const loops = all.some(({ from, to }) => {
    const [a, b] = [at.get(tableKey(from)), at.get(tableKey(to))];
    return a !== undefined && b !== undefined && a.x === b.x;
  });
  const lines = all.flatMap(({ from, to, key }, index): MapLine[] => {
    const [a, b] = [at.get(tableKey(from)), at.get(tableKey(to))];
    if (!a || !b) return [];
    const path = pathOf(a, b, rowY(a, key.columns[0]), rowY(b, key.referencedColumns[0]));
    return [{ id: `${index}`, from: a.key, to: b.key, path }];
  });
  return {
    width: width + marginPx + (loops ? loopPx : 0),
    height: boxes.length > 0 ? top - gapYPx * 2 + marginPx : 0,
    boxes,
    lines,
  };
}
