import { REST, type AreaLink } from "./areas";

/** What a line over the middle of another area costs, in widths of an area. */
const CROSSING = 2;
/** How near to the middle of an area a line counts as over it. */
const NEAR = 0.35;
/** Enough for the areas that fit. The search mostly ends after three or four. */
const PASSES = 24;

/**
 * Puts areas into rows of `columns`, so that connected ones are near each other and few lines run
 * across an area between two others. The tables that are in no area stay at the end.
 */
export function arrange(
  keys: readonly string[],
  links: readonly AreaLink[],
  columns: number,
): string[] {
  const placed = keys.filter((key) => key !== REST);
  const end = keys.filter((key) => key === REST);

  const cost = (order: readonly string[]): number => {
    const all = [...order, ...end];
    const cells = all.map((_, at) => ({ x: at % columns, y: Math.floor(at / columns) }));
    const at = new Map(all.map((key, index) => [key, index]));
    let sum = 0;
    for (const { between, keys: weight } of links) {
      const [i, j] = [at.get(between[0]) ?? -1, at.get(between[1]) ?? -1];
      const [p, q] = [cells[i], cells[j]];
      if (!p || !q) continue;
      const [dx, dy] = [q.x - p.x, q.y - p.y];
      const length = Math.hypot(dx, dy);
      const crossed = cells.filter((cell, index) => {
        if (index === i || index === j) return false;
        const along = ((cell.x - p.x) * dx + (cell.y - p.y) * dy) / length;
        const beside = Math.abs((cell.x - p.x) * dy - (cell.y - p.y) * dx) / length;
        return along > 0 && along < length && beside < NEAR;
      }).length;
      sum += Math.sqrt(weight) * (length + crossed * CROSSING);
    }
    return sum;
  };

  let least = cost(placed);
  for (let pass = 0; pass < PASSES; pass += 1) {
    let better = false;
    for (let a = 0; a < placed.length; a += 1) {
      for (let b = a + 1; b < placed.length; b += 1) {
        const tried = [...placed];
        [tried[a], tried[b]] = [placed[b] ?? REST, placed[a] ?? REST];
        const now = cost(tried);
        if (now >= least) continue;
        placed.splice(0, placed.length, ...tried);
        least = now;
        better = true;
      }
    }
    if (!better) break;
  }
  return [...placed, ...end];
}
