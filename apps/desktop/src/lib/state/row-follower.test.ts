import { defaults, type FoundRows, type Request } from "@mirno/contracts";
import { describe, expect, it, vi } from "vitest";
import { linksOf, readFirst } from "../follow/links";
import { open as window } from "../testing/harness";
import type { AppState } from "./app.svelte";
import { RowTab } from "./tabs.svelte";

const LOCAL = "con_lumen_local";
const named = (app: AppState, name: string) =>
  app.connections.catalogOf(LOCAL)!.tables.find((table) => table.name === name)!;

/** The window with the rows of a table in front, and the row of one of them to walk from. */
async function start(name = "events") {
  const { app, transport } = await window("fresh");
  const asked = vi.spyOn(app.client, "request");
  app.connections.ensureCatalog(LOCAL);
  await vi.waitFor(() => expect(app.connections.catalogOf(LOCAL)).not.toBeNull());
  await app.tables.open(app.connection(LOCAL)!, named(app, name));
  const query = app.tabs.activeQuery!;
  await vi.waitFor(() => expect(query.shownResult?.status).toBe("ready"));
  const resultId = query.shownResult!.resultId!;
  const open = async (row: number) => {
    app.rows.open(LOCAL, { resultId, row }, named(app, name));
    const tab = app.tabs.active as RowTab;
    await app.rows.read(tab);
    return tab;
  };
  const follows = () =>
    asked.mock.calls.map(([r]) => r as Request).filter((r) => r.kind === "followRow");
  return { app, open, follows, service: transport.service };
}

/** The row in the middle, as a read of it gave it. */
function ownOf(tab: RowTab): FoundRows {
  const own = tab.here?.own;
  if (own?.kind !== "read") throw new Error("the row was not read");
  return own.found;
}

const label = (tab: RowTab) => `${tab.here!.table.name} ${tab.here!.label.key}`;

describe("following a row", () => {
  it("reads the row as a whole, and what is quick to read about it", async () => {
    const { app, open } = await start();
    const tab = await open(0);
    expect(label(tab)).toBe("events 9000");
    const [link] = linksOf(
      app.connections.catalogOf(LOCAL)!.tables,
      named(app, "events"),
    ).belongsTo;
    const read = tab.here!.links.get(link!.id);
    expect(read?.kind === "read" && read.found.rows[0]![0]).toEqual({ t: "int", v: "100" });
  });

  it("leaves what takes long until someone asks", async () => {
    const { app, open, follows } = await start("accounts");
    const tables = app.connections.catalogOf(LOCAL)!.tables;
    const links = linksOf(tables, named(app, "accounts"));
    const tab = await open(0);
    expect(tab.here!.links.size).toBe(readFirst(links).length);
    const before = follows().length;
    await app.rows.read(tab);
    expect(follows()).toHaveLength(before);
    await app.rows.look(tab.here!, links.pointsHere[0]!);
    expect(follows()).toHaveLength(before + 1);
  });

  it("walks on to a row it found, and back without reading again", async () => {
    const { app, open, follows } = await start();
    const tab = await open(0);
    const read = [...tab.here!.links.values()][0]!;
    if (read.kind !== "read") throw new Error("the account was not read");
    app.rows.go(tab, read.found, 0);
    expect(label(tab)).toBe("accounts 100");
    await app.rows.read(tab);
    expect(tab.steps).toHaveLength(2);
    const before = follows().length;
    tab.backTo(0);
    await app.rows.read(tab);
    expect(label(tab)).toBe("events 9000");
    expect(follows()).toHaveLength(before);
  });

  it("keeps only so many steps", async () => {
    const { app, open } = await start();
    const tab = await open(0);
    const own = ownOf(tab);
    for (let at = 0; at < defaults.row.stepsMax + 2; at += 1) app.rows.go(tab, own, 0);
    expect(tab.steps).toHaveLength(defaults.row.stepsMax);
  });

  it("stops reading about a row that was left", async () => {
    const { app, open, follows } = await start();
    const tab = await open(0);
    const own = ownOf(tab);
    app.rows.go(tab, own, 0);
    const reading = app.rows.read(tab);
    tab.backTo(0);
    await reading;
    const last = follows().at(-1);
    expect(last?.kind === "followRow" && last.link).toBeNull();
  });

  it("says what went wrong in its place, and reads nothing while disconnected", async () => {
    const { app, open, follows, service } = await start();
    const tab = await open(0);
    service.expire(tab.here!.place.resultId);
    const [link] = linksOf(
      app.connections.catalogOf(LOCAL)!.tables,
      named(app, "events"),
    ).belongsTo;
    await app.rows.look(tab.here!, link!);
    expect(tab.here!.links.get(link!.id)).toMatchObject({
      kind: "failed",
      message: expect.stringMatching(/no longer kept/),
    });
    await app.connections.disconnect(LOCAL);
    const before = follows().length;
    app.rows.go(tab, ownOf(tab), 0);
    await app.rows.read(tab);
    expect(follows()).toHaveLength(before);
  });

  it("closes with its connection", () => {
    const tab = new RowTab(LOCAL);
    expect(tab.connectionRemoved({ id: LOCAL } as never)).toBe("close");
    expect(tab.connectionRemoved({ id: "other" } as never)).toBe("unaffected");
  });
});
