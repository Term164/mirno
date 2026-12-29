import type { Catalog, Connection, MirnoClient } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { lumenConnections } from "../testing/lumen";
import { ConnectionsState } from "./connections.svelte";

interface Pending {
  refresh: boolean;
  answer: (catalog: Catalog) => void;
  fail: (error: Error) => void;
}

/** A service whose catalog answers wait until the test sends them. */
function held() {
  const asked: Pending[] = [];
  const client = {
    request: (request: { kind: string; refresh?: boolean }) =>
      new Promise((resolve, reject) => {
        if (request.kind !== "getCatalog") throw new Error(`unexpected ${request.kind}`);
        asked.push({
          refresh: request.refresh === true,
          answer: (catalog) => resolve({ catalog }),
          fail: reject,
        });
      }),
  } as unknown as MirnoClient;
  const state = new ConnectionsState({ client, report: () => undefined });
  return { state, asked };
}

/** A catalog told apart by the time it was indexed. */
const catalogOf = (indexedAt: string): Catalog => ({
  target: {
    projectId: "prj",
    connectionId: "con",
    revision: 1,
    database: "db",
  },
  indexedAt,
  tables: [],
  objects: { routines: [], types: [], sequences: [], incomplete: null },
});
const connection = (): Connection => lumenConnections()[0]!;
const tick = () => new Promise<void>((resolve) => queueMicrotask(resolve));

describe("catalog loading", () => {
  it("reads once for the views that show it, and not again by itself after a failure", async () => {
    const { state, asked } = held();
    const one = connection();
    state.ensureCatalog(one.id);
    expect(asked).toHaveLength(0);
    state.changed(one);
    state.ensureCatalog(one.id);
    state.ensureCatalog(one.id);
    expect(asked).toHaveLength(1);
    asked[0]!.fail(new Error("no answer"));
    await expect.poll(() => state.catalogs.get(one.id)?.status).toBe("error");
    state.ensureCatalog(one.id);
    expect(asked).toHaveLength(1);
    expect(state.catalogOf(one.id)).toBeNull();
  });

  it("reads again when a new copy took the place of the database, where it was read before", async () => {
    const { state, asked } = held();
    const one = connection();
    const copy = { ...one, replacedAt: "2026-12-29T06:00:00Z" };
    state.changed(one);
    state.changed(copy);
    expect(asked).toHaveLength(0);
    state.ensureCatalog(one.id);
    asked[0]!.answer(catalogOf("old copy"));
    await expect.poll(() => state.catalogs.get(one.id)?.status).toBe("ready");
    state.changed({ ...copy });
    expect(asked).toHaveLength(1);
    state.changed({ ...copy, replacedAt: "2026-12-30T06:00:00Z" });
    expect(asked).toHaveLength(2);
  });

  it("keeps the newest answer when an older one arrives last", async () => {
    const { state, asked } = held();
    const { id } = connection();
    const first = state.loadCatalog(id);
    const second = state.loadCatalog(id, true);
    expect(asked).toHaveLength(2);
    asked[1]!.answer(catalogOf("new"));
    await second;
    asked[0]!.answer(catalogOf("old"));
    await first;
    expect(state.catalogs.get(id)?.catalog).toEqual(catalogOf("new"));
  });

  it("starts a refresh even while an earlier read is still running", async () => {
    const { state, asked } = held();
    const { id } = connection();
    void state.loadCatalog(id);
    void state.loadCatalog(id, true);
    expect(asked.map((a) => a.refresh)).toEqual([false, true]);
  });

  it("drops the answer to a read of an older revision", async () => {
    const { state, asked } = held();
    const before = connection();
    state.changed(before);
    const stale = state.loadCatalog(before.id);
    state.changed({ ...before, revision: before.revision + 1 });
    expect(state.catalogs.has(before.id)).toBe(false);
    const fresh = state.loadCatalog(before.id);
    asked[1]!.answer(catalogOf("revision two"));
    await fresh;
    asked[0]!.answer(catalogOf("revision one"));
    await stale;
    expect(state.catalogs.get(before.id)?.catalog).toEqual(catalogOf("revision two"));
  });

  it("does not bring back the catalog of a removed connection", async () => {
    const { state, asked } = held();
    const one = connection();
    state.changed(one);
    const read = state.loadCatalog(one.id);
    state.removed(one.id);
    asked[0]!.answer(catalogOf("late"));
    await read;
    expect(state.catalogs.has(one.id)).toBe(false);
  });

  it("does not let a late failure replace a newer answer", async () => {
    const { state, asked } = held();
    const { id } = connection();
    const first = state.loadCatalog(id);
    const second = state.loadCatalog(id, true);
    asked[1]!.answer(catalogOf("new"));
    await second;
    asked[0]!.fail(new Error("gone"));
    await first;
    await tick();
    expect(state.catalogs.get(id)?.status).toBe("ready");
  });
});
