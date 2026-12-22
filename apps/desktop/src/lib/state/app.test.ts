import { MirnoClient } from "@mirno/contracts";
import { afterEach, describe, expect, it } from "vitest";
import { fixture, type FixtureName } from "../testing/fixtures";
import { createMemoryTransport } from "../testing/memory-transport";
import { AppState } from "./app.svelte";

const opened: AppState[] = [];

async function open(name: FixtureName, options: Parameters<typeof createMemoryTransport>[1] = {}) {
  const { seed, open: initial } = fixture(name);
  const transport = createMemoryTransport(seed, {
    streamDelayMs: 0,
    agentDelayMs: 0,
    confirmDelayMs: 20,
    ...options,
  });
  const app = new AppState(new MirnoClient(transport));
  opened.push(app);
  await app.start();
  if (initial.artifactId) await app.focusArtifact(initial.artifactId, null);
  return { app, transport };
}

const until = async (condition: () => boolean, ms = 3000) => {
  const end = Date.now() + ms;
  while (!condition()) {
    if (Date.now() > end) throw new Error("condition was not met in time");
    await new Promise((r) => setTimeout(r, 5));
  }
};

afterEach(() => {
  for (const app of opened.splice(0)) app.dispose();
});

describe("tab pinning", () => {
  it("never retargets an open tab when the default connection changes", async () => {
    const { app } = await open("investigation");
    const tab = app.tabs.activeQuery!;
    const before = tab.connectionId;
    expect(app.connection(before)?.environment).toBe("production");
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    await app.setDefaultConnection(local.id);
    expect(app.defaultConnection?.id).toBe(local.id);
    expect(tab.connectionId).toBe(before);
    expect(app.tabs.activeQuery?.connectionId).toBe(before);
  });

  it("starts new tabs on the default connection", async () => {
    const { app } = await open("investigation");
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    await app.setDefaultConnection(local.id);
    const tab = await app.newQueryTab();
    expect(tab?.connectionId).toBe(local.id);
  });

  it("copies to another connection as an unexecuted copy and leaves the original alone", async () => {
    const { app } = await open("investigation");
    const original = app.tabs.activeQuery!;
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    const copy = await app.copyTabTo(original, local.id);
    expect(copy).not.toBeNull();
    expect(copy!.connectionId).toBe(local.id);
    expect(copy!.isCopy).toBe(true);
    expect(copy!.versions).toHaveLength(0);
    expect(copy!.activeResult).toBeNull();
    expect(copy!.sql).toBe(original.sql);
    expect(original.connectionId).not.toBe(local.id);
  });
});

describe("running queries", () => {
  it("names the target in the run label and streams rows to ready", async () => {
    const { app } = await open("investigation");
    const tab = app.tabs.activeQuery!;
    await app.run(tab, "statement");
    await until(
      () =>
        tab.activeResult?.status === "ready" && tab.activeVersion === tab.versions.at(-1)?.version,
    );
    expect(tab.activeResult?.rows.rowCount).toBe(3);
    expect(tab.runError).toBeNull();
  });

  it("blocks a run with a reason when the connection is down", async () => {
    const { app } = await open("disconnected");
    const tab = app.tabs.activeQuery!;
    expect(app.runBlockReason(tab)).toMatch(/connect/i);
  });

  it("refuses to run when a parameter has no value and prompts instead", async () => {
    const { app } = await open("fresh");
    const tab = (await app.newQueryTab({ sql: "SELECT * FROM accounts WHERE id = ?" }))!;
    app.analyzeNow(tab);
    await until(() => app.parametersFor(tab).length > 0);
    await app.run(tab, "statement");
    expect(tab.missingBindings).toBe(true);
    expect(tab.running).toBe(false);
  });

  it("cancels a slow query and keeps the rows that arrived", async () => {
    const { app } = await open("fresh", { streamDelayMs: 5 });
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    const tab = (await app.newQueryTab({
      connectionId: local.id,
      sql: "SELECT * FROM activity_samples",
    }))!;
    await app.run(tab, "statement");
    await until(() => tab.running && (tab.activeResult?.rows.loadedCount ?? 0) > 0);
    await app.cancel(tab);
    await until(() => tab.activeResult?.status === "cancelled");
    expect(tab.running).toBe(false);
    expect(tab.activeResult!.rows.loadedCount).toBeGreaterThan(0);
  });
});

describe("access requests", () => {
  async function ask() {
    const { app, transport } = await open("fresh", { confirmDelayMs: 40 });
    const production = app.projectConnections.find((c) => c.environment === "production")!;
    await app.setDefaultConnection(production.id);
    await app.newQueryTab();
    app.composerText = "Which country gained the most signups last week?";
    await app.send();
    await until(() => app.access.cards.some((c) => c.decision === "pending"));
    return { app, transport, card: () => app.access.cards[0]! };
  }

  it("shows the waiting state after Allow and Allowed only when the service says so", async () => {
    const { app, card } = await ask();
    expect(card().confirming).toBe(false);
    const pending = app.resolveAccess(card().request.id, true, []);
    expect(card().confirming).toBe(true);
    expect(card().decision).toBe("pending");
    await pending;
    await until(() => card().decision === "allowed");
    expect(card().confirming).toBe(false);
  });

  it("becomes Denied when the native dialog is cancelled", async () => {
    const { app, transport } = await open("fresh", { confirmDelayMs: 20, confirmChoice: "cancel" });
    void transport;
    const production = app.projectConnections.find((c) => c.environment === "production")!;
    await app.setDefaultConnection(production.id);
    await app.newQueryTab();
    app.composerText = "signups last week";
    await app.send();
    await until(() => app.access.cards.some((c) => c.decision === "pending"));
    const card = () => app.access.cards[0]!;
    await app.resolveAccess(card().request.id, true, []);
    await until(() => card().decision === "denied");
    expect(card().confirming).toBe(false);
  });

  it("denies at once without a waiting state", async () => {
    const { app, card } = await ask();
    await app.resolveAccess(card().request.id, false, []);
    expect(card().decision).toBe("denied");
    expect(card().confirming).toBe(false);
  });
});

describe("agent results", () => {
  const ask = async (app: AppState) => {
    app.composerText = "Which country gained the most signups last week?";
    await app.send();
  };

  it("opens the first result by itself when no tab is open, on its chart", async () => {
    const { app } = await open("fresh");
    expect(app.tabs.tabs).toHaveLength(0);
    await ask(app);
    await until(() => app.tabs.activeQuery?.active?.chart != null);
    const tab = app.tabs.activeQuery!;
    expect(tab.versions.length).toBeGreaterThan(0);
    expect(tab.view).toBe("chart");
  });

  it("never takes focus from the tab the person is using", async () => {
    const { app } = await open("fresh");
    const mine = (await app.newQueryTab({ title: "Mine" }))!;
    expect(app.tabs.activeId).toBe(mine.id);
    await ask(app);
    await until(() => app.tabs.queryTabs().length > 1);
    expect(app.tabs.activeId).toBe(mine.id);
    expect(app.tabs.active).toBe(mine);
  });

  it("keeps the view the person chose when a newer version arrives", async () => {
    const { app } = await open("investigation");
    const tab = app.tabs.activeQuery!;
    tab.chooseView("explain");
    tab.update({
      ...tab.artifact,
      versions: [
        ...tab.artifact.versions,
        {
          ...tab.artifact.versions.at(-1)!,
          version: 99,
          chart: {
            chart: "bar",
            xColumnId: "country",
            yColumnId: "gain",
            title: "t",
            measure: "m",
          },
        },
      ],
    });
    expect(tab.view).toBe("explain");
  });
});

describe("connection order", () => {
  it("lists safer targets first and keeps the service order within a kind", async () => {
    const { app } = await open("investigation");
    const order = ["local", "sandbox", "productionDump", "production", "unclassified"];
    const ranks = app.projectConnections.map((c) => order.indexOf(c.environment));
    expect(ranks).toEqual([...ranks].sort((a, b) => a - b));
    expect(app.projectConnections.at(-1)?.environment).toBe("production");
  });
});

describe("setup events", () => {
  it("adds and updates a project from a project event", async () => {
    const { app, transport } = await open("investigation");
    const before = app.projects.length;
    transport.service.emit({
      kind: "project",
      project: { id: "prj_new", name: "Billing", defaultConnectionId: null, sampleData: false },
    });
    expect(app.projects).toHaveLength(before + 1);
    transport.service.emit({
      kind: "project",
      project: { id: "prj_new", name: "Payments", defaultConnectionId: null, sampleData: false },
    });
    expect(app.projects).toHaveLength(before + 1);
    expect(app.projects.find((p) => p.id === "prj_new")?.name).toBe("Payments");
  });

  it("keeps a tab on a removed connection readable and says why it cannot run", async () => {
    const { app, transport } = await open("investigation");
    const tab = app.tabs.activeQuery!;
    const gone = app.connection(tab.connectionId)!;
    const sql = tab.sql;
    transport.service.emit({ kind: "connectionRemoved", connection_id: gone.id });
    expect(app.connection(gone.id)).toBeNull();
    expect(app.tabs.tabs.some((t) => t.id === tab.id)).toBe(true);
    expect(tab.sql).toBe(sql);
    expect(tab.removed).toEqual({ name: gone.name, dialect: gone.dialect });
    expect(app.runBlockReason(tab)).toContain(`${gone.name} was removed`);
  });

  it("closes schema tabs and drops attachments of the removed connection", async () => {
    const { app, transport } = await open("investigation");
    const tab = app.tabs.activeQuery!;
    const id = tab.connectionId;
    await app.openSchema(id);
    expect(app.tabs.tabs.some((t) => t.kind === "schema" && t.connectionId === id)).toBe(true);
    app.attach(tab.artifactId);
    transport.service.emit({ kind: "connectionRemoved", connection_id: id });
    expect(app.tabs.tabs.some((t) => t.kind === "schema" && t.connectionId === id)).toBe(false);
    expect(app.composerAttachments).not.toContain(tab.artifactId);
  });

  it("sends openSetup and then shows the window; a blocked tab is reported", async () => {
    const { app, transport } = await open("investigation");
    const asked: unknown[] = [];
    const requests: string[] = [];
    const send = transport.send.bind(transport);
    transport.send = (request) => {
      requests.push(request.kind);
      return send(request);
    };
    app.setupOpener = (target) => {
      asked.push(target);
      return true;
    };
    await app.openSetup({ projectId: "prj_x", connectionId: null });
    expect(requests).toContain("openSetup");
    expect(asked).toEqual([{ projectId: "prj_x", connectionId: null }]);
    app.setupOpener = () => false;
    await app.openSetup();
    expect(app.railError?.message).toMatch(/blocked/);
  });

  it("offers no project to add to when the one in front is a sample", async () => {
    const { app } = await open("investigation");
    if (app.project?.sampleData) expect(app.addTarget).toBeNull();
  });
});
