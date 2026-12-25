/** Keys whose value says which variant or state a thing is in, so it is compared as written. */
const KEPT = new Set(["kind", "code", "dialect", "environment", "permission"]);

/**
 * What a value looks like without the parts that differ between two services: ids, times and
 * text. A string is one type or several joined by "|". Objects keep their keys, and a key that
 * only some elements of a list have ends in "?". A list is its one merged element shape.
 */
export type Shape = string | Shape[] | { [key: string]: Shape };

const typeOf = (shape: Shape): string =>
  typeof shape === "string" ? shape : Array.isArray(shape) ? "array" : "object";

function alternatives(shape: string): string[] {
  return shape.split("|");
}

function mergeStrings(a: string, b: string): string {
  return [...new Set([...alternatives(a), ...alternatives(b)])].sort().join("|");
}

/** The shape that fits both. Used for the elements of a list. */
export function merge(a: Shape, b: Shape): Shape {
  if (typeof a === "string" && typeof b === "string") return mergeStrings(a, b);
  if (Array.isArray(a) && Array.isArray(b)) {
    if (a.length === 0) return b;
    if (b.length === 0) return a;
    return [merge(a[0]!, b[0]!)];
  }
  if (typeOf(a) === "object" && typeOf(b) === "object") {
    const left = a as { [key: string]: Shape };
    const right = b as { [key: string]: Shape };
    const bare = (key: string) => key.replace(/\?$/, "");
    const names = new Set([...Object.keys(left), ...Object.keys(right)].map(bare));
    const out: { [key: string]: Shape } = {};
    for (const name of [...names].sort()) {
      const l = left[name] ?? left[`${name}?`];
      const r = right[name] ?? right[`${name}?`];
      const optional =
        l === undefined || r === undefined || `${name}?` in left || `${name}?` in right;
      out[optional ? `${name}?` : name] = l === undefined ? r! : r === undefined ? l : merge(l, r);
    }
    return out;
  }
  return mergeStrings(typeOf(a), typeOf(b));
}

export function shapeOf(value: unknown, key?: string, inList = false): Shape {
  if (value === null) return "null";
  if (Array.isArray(value)) {
    let merged: Shape | null = null;
    for (const item of value) {
      const shape = shapeOf(item, undefined, true);
      merged = merged === null ? shape : merge(merged, shape);
    }
    return merged === null ? [] : [merged];
  }
  switch (typeof value) {
    case "object": {
      const out: { [key: string]: Shape } = {};
      for (const name of Object.keys(value as object).sort())
        out[name] = shapeOf((value as Record<string, unknown>)[name], name, inList);
      return out;
    }
    case "string":
      // Inside a list the variants depend on which rows the data happens to hold.
      return !inList && key !== undefined && KEPT.has(key) ? `"${value}"` : "string";
    default:
      return typeof value;
  }
}

export interface Difference {
  path: string;
  memory: string;
  service: string;
}

const LONGEST = 140;

const show = (shape: Shape | undefined): string => {
  if (shape === undefined) return "missing";
  const text = JSON.stringify(shape);
  return text.length > LONGEST ? `${text.slice(0, LONGEST)}...` : text;
};

/** Where two shapes part. Empty when they agree. A list that only one of them fills is a part. */
export function differences(memory: Shape, service: Shape, path = "$"): Difference[] {
  if (typeof memory === "string" && typeof service === "string") {
    const theirs = new Set(alternatives(service));
    return alternatives(memory).some((type) => theirs.has(type))
      ? []
      : [{ path, memory: show(memory), service: show(service) }];
  }
  if (typeof memory === "string" || typeof service === "string") {
    // A value that is sometimes an object or a list cannot be looked into further.
    const text = (typeof memory === "string" ? memory : service) as string;
    const other = typeOf(typeof memory === "string" ? service : memory);
    return alternatives(text).includes(other)
      ? []
      : [{ path, memory: show(memory), service: show(service) }];
  }
  if (Array.isArray(memory) || Array.isArray(service)) {
    if (!Array.isArray(memory) || !Array.isArray(service))
      return [{ path, memory: show(memory), service: show(service) }];
    if (memory.length === 0 && service.length === 0) return [];
    if (memory.length === 0 || service.length === 0)
      return [{ path: `${path}[]`, memory: show(memory), service: show(service) }];
    return differences(memory[0]!, service[0]!, `${path}[]`);
  }
  const out: Difference[] = [];
  const bare = (key: string) => key.replace(/\?$/, "");
  const names = new Set([...Object.keys(memory), ...Object.keys(service)].map(bare));
  for (const name of [...names].sort()) {
    const left = memory[name] ?? memory[`${name}?`];
    const right = service[name] ?? service[`${name}?`];
    if (left === undefined || right === undefined) {
      // A key some elements lack is written with "?", so only a plain key can be missing.
      const plainOnMemory = left !== undefined && name in memory;
      const plainOnService = right !== undefined && name in service;
      if (plainOnMemory || plainOnService)
        out.push({ path: `${path}.${name}`, memory: show(left), service: show(right) });
    } else out.push(...differences(left, right, `${path}.${name}`));
  }
  return out;
}
