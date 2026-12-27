import { MirnoClient, type Connection, type Proposal } from "@mirno/contracts";
import { afterEach, describe, expect, it } from "vitest";
import { fixture } from "../testing/fixtures";
import { lumenConnections } from "../testing/lumen";
import { createMemoryTransport } from "../testing/memory-transport";
import { AppState } from "./app.svelte";
import { ProposalTab, SchemaTab, TabSet, type TabLookup } from "./tabs.svelte";

const connections = lumenConnections();
const local: Connection = connections[0]!;
const other: Connection = connections[1]!;
const proposal = {
  id: "prop_1",
  title: "Close test accounts",
  target: { projectId: local.projectId, connectionId: other.id, revision: 1, database: "d" },
} as unknown as Proposal;

const lookup: TabLookup = {
  connection: (id) => connections.find((c) => c.id === id) ?? null,
  proposal: (id) => (id === proposal.id ? proposal : null),
};

describe("closing a tab", () => {
  it("lets a tab that holds nothing to save close at once", async () => {
    await expect(new SchemaTab(local.id).requestClose()).resolves.toBe("closed");
    await expect(new ProposalTab(proposal.id).requestClose()).resolves.toBe("closed");
  });
});

describe("each kind of tab describes itself", () => {
  it("names a schema tab after its connection and closes it when that connection goes", () => {
    const tab = new SchemaTab(local.id);
    expect(tab.label(lookup)).toBe(`Schema · ${local.name}`);
    expect(tab.typeLabel).toBe("Schema");
    expect(tab.connectionOf()).toBe(local.id);
    expect(tab.renamable).toBe(false);
    expect(tab.busy).toBe(false);
    expect(tab.artifactId).toBeNull();
    expect(tab.connectionRemoved(local)).toBe("close");
    expect(tab.connectionRemoved(other)).toBe("unaffected");
  });

  it("names a proposal tab after the proposal and follows its target", () => {
    const tab = new ProposalTab(proposal.id);
    expect(tab.label(lookup)).toBe("Close test accounts");
    expect(tab.connectionOf(lookup)).toBe(other.id);
    expect(tab.renamable).toBe(false);
    expect(tab.connectionRemoved()).toBe("unaffected");
  });

  it("falls back to plain words while a proposal is not loaded", () => {
    const tab = new ProposalTab("prop_unknown");
    expect(tab.label(lookup)).toBe("Change proposal");
    expect(tab.connectionOf(lookup)).toBeNull();
  });
});

describe("a query tab", () => {
  const apps: AppState[] = [];
  afterEach(() => {
    for (const app of apps.splice(0)) app.dispose();
  });

  it("is renamable, shows its title and marks itself when its connection goes", async () => {
    const app = new AppState(
      new MirnoClient(createMemoryTransport(fixture("investigation").seed, { agentDelayMs: 0 })),
    );
    apps.push(app);
    await app.start();
    const tab = (await app.queries.newQueryTab({ title: "Mine" }))!;
    expect(tab.renamable).toBe(true);
    expect(tab.typeLabel).toBe("SQL");
    expect(tab.label()).toBe("Mine");
    expect(tab.artifactId).toBe(tab.artifact.id);
    const gone = app.connection(tab.connectionId)!;
    expect(tab.connectionRemoved(gone)).toBe("keep");
    expect(tab.removed).toEqual({ name: gone.name, dialect: gone.dialect });
  });

  it("takes a statement in the place of the one it stands for, and leaves the rest", async () => {
    const app = new AppState(
      new MirnoClient(createMemoryTransport(fixture("investigation").seed, { agentDelayMs: 0 })),
    );
    apps.push(app);
    await app.start();
    const fresh = async (sql: string) => (await app.queries.newQueryTab({ sql }))!;
    const one = { label: "$1", type: "int", value: { t: "int", v: "1" } } as const;
    const two = { label: "$1", type: "int", value: { t: "int", v: "2" } } as const;

    const several = await fresh("SELECT 1;\nSELEC $1;\nSELECT 3");
    several.setParam(0, one);
    several.replaceStatement("SELEC $1", "SELECT $1", [two]);
    expect(several.sql).toBe("SELECT 1;\nSELECT $1;\nSELECT 3");
    expect(several.params[0]).toEqual(one);

    const alone = await fresh("SELEC $1;");
    alone.setParam(0, one);
    alone.replaceStatement("SELEC $1", "SELECT $1", [two]);
    expect(alone.sql).toBe("SELECT $1;");
    expect(alone.params[0]).toEqual(two);

    // Edited in the meantime, so what the person wrote stays.
    const edited = await fresh("SELECT 7");
    edited.replaceStatement("SELECT 6", "SELECT 8", []);
    expect(edited.sql).toBe("SELECT 7;\n\nSELECT 8");

    const empty = await fresh("");
    empty.replaceStatement(null, "SELECT 9", []);
    expect(empty.sql).toBe("SELECT 9");
  });
});

describe("a set of tabs", () => {
  it("opens a tab once and moves on to its neighbour when the active one closes", () => {
    const set = new TabSet();
    const a = set.open(new SchemaTab("a"));
    const b = set.open(new SchemaTab("b"));
    expect(set.open(new SchemaTab("a"))).toBe(a);
    expect(set.tabs).toHaveLength(2);
    expect(set.activeId).toBe(a.id);
    set.close(a.id);
    expect(set.activeId).toBe(b.id);
  });
});
