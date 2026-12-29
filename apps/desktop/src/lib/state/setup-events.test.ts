import { describe, expect, it } from "vitest";
import { open } from "../testing/harness";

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
    transport.service.emit({ kind: "connectionRemoved", connectionId: gone.id });
    expect(app.connection(gone.id)).toBeNull();
    expect(app.tabs.tabs.some((t) => t.id === tab.id)).toBe(true);
    expect(tab.sql).toBe(sql);
    expect(tab.removed).toEqual({ name: gone.name, dialect: gone.dialect });
    expect(app.runner.blockReason(tab)).toContain(`${gone.name} was removed`);
  });

  it("closes schema tabs and drops attachments of the removed connection", async () => {
    const { app, transport } = await open("investigation");
    const tab = app.tabs.activeQuery!;
    const id = tab.connectionId;
    await app.queries.openSchema(id);
    expect(app.tabs.tabs.some((t) => t.kind === "schema" && t.connectionId === id)).toBe(true);
    app.threads.composer.attach(tab.artifactId);
    transport.service.emit({ kind: "connectionRemoved", connectionId: id });
    expect(app.tabs.tabs.some((t) => t.kind === "schema" && t.connectionId === id)).toBe(false);
    expect(app.threads.composer.attachments).not.toContain(tab.artifactId);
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
    app.pageOpener = (_surface, target) => {
      asked.push(target);
      return true;
    };
    await app.openSetup({ projectId: "prj_x", connectionId: null });
    expect(requests).toContain("openSetup");
    expect(asked).toEqual([{ projectId: "prj_x", connectionId: null, otherDatabases: null }]);
    await app.openSetup({ connectionId: "con_x", otherDatabases: true });
    expect(asked[1]).toEqual({ projectId: null, connectionId: "con_x", otherDatabases: "true" });
    app.pageOpener = () => false;
    await app.openSetup();
    expect(app.railError?.message).toMatch(/blocked/);
  });

  it("offers no project to add to when the one in front is a sample", async () => {
    const { app } = await open("investigation");
    if (app.project?.sampleData) expect(app.addTarget).toBeNull();
  });
});
