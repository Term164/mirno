import { describe, expect, it } from "vitest";
import type { Connection } from "@mirno/contracts";
import { groupByServer } from "./servers";

const connection = (name: string, server?: string) =>
  ({
    id: name,
    name,
    ...(server ? { server: { id: server, name: server } } : {}),
  }) as Connection;

describe("connections by server", () => {
  it("puts those of one server together and the others first", () => {
    const groups = groupByServer([
      connection("a", "S"),
      connection("b"),
      connection("c", "T"),
      connection("d", "S"),
    ]);
    expect(groups.map((g) => [g.server, g.connections.map((c) => c.name)])).toEqual([
      [null, ["b"]],
      ["S", ["a", "d"]],
      ["T", ["c"]],
    ]);
  });

  it("has no group for nothing", () => {
    expect(groupByServer([])).toEqual([]);
  });
});
