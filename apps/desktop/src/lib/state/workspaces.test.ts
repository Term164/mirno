import { describe, expect, it } from "vitest";
import { gate, lost, open, secondProject } from "../testing/harness";
import { settle, until } from "../testing/wait";
import type { AppState } from "./app.svelte";

describe("tabs and projects", () => {
  it("does not bring a closed tab back when its query ends", async () => {
    const { app, transport } = await open("fresh");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    const artifact = tab.artifact;
    await app.queries.closeTab(tab.id);
    app.handle({ kind: "artifact", artifact });
    expect(app.tabs.find(tab.id)).toBeUndefined();
    // Opening it on purpose still works.
    await app.queries.focusArtifact(artifact.id, null);
    expect(app.tabs.find(tab.id)).toBeDefined();
    void transport;
  });

  it("runs a tab that was closed and opened again from a message", async () => {
    const { app } = await open("fresh");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    await app.queries.closeTab(tab.id);
    await app.queries.focusArtifact(tab.artifactId, null);
    const again = app.tabs.activeQuery!;
    await app.runner.run(again);
    expect(again.runError).toBeNull();
    expect(again.versions).toHaveLength(1);
  });

  it("runs a tab that came back with its thread", async () => {
    const { app } = await open("fresh");
    // A thread from before, which this window has not shown yet.
    const { thread } = await app.client.request({
      kind: "createThread",
      projectId: app.projectId!,
      title: "Before",
    });
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1", threadId: thread.id }))!;
    await app.queries.closeTab(tab.id);
    await app.threads.conversations.open(thread.id);
    const again = app.tabs.find(tab.id);
    if (again?.kind !== "query") throw new Error("the tab did not come back");
    await app.runner.run(again);
    expect(again.runError).toBeNull();
    expect(again.versions).toHaveLength(1);
  });

  it("keeps what is being written in its own project, also when it could not be sent", async () => {
    const { app, transport } = await open("fresh");
    const { composer } = app.threads;
    const first = app.projectId!;
    const threads = gate(transport, "createThread");
    threads.close();
    gate(transport, "sendPrompt").fail(lost);
    composer.text = "For the first";
    const sending = composer.send();
    await until(() => threads.seen.length === 1);
    await app.selectProject(secondProject(app, transport).id);
    expect(composer.text).toBe("");
    expect(composer.sending).toBe(false);
    composer.text = "For the second";
    await threads.release();
    await sending;
    expect(composer.text).toBe("For the second");
    await app.selectProject(first);
    expect(composer.text).toBe("For the first");
  });

  it("keeps the current connection of each project", async () => {
    const { app, transport } = await open("fresh");
    const first = app.projectId!;
    const picked = app.projectConnections.find((c) => c.id !== app.defaultConnection?.id)!;
    await app.chooseConnection(picked.id);
    await app.selectProject(secondProject(app, transport).id);
    expect(app.defaultConnection?.id).toBe("con_other");
    await app.selectProject(first);
    expect(app.defaultConnection?.id).toBe(picked.id);
  });

  it("shows a tab another program asked for, in its own project", async () => {
    const { app, transport } = await open("fresh");
    const first = app.projectId!;
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    const { artifact } = tab;
    await app.queries.closeTab(tab.id);
    app.handle({ kind: "artifactRequested", artifact });
    expect(app.tabs.active?.id).toBe(artifact.id);

    await app.selectProject(secondProject(app, transport).id);
    await app.queries.newQueryTab({ sql: "SELECT 2" });
    app.handle({ kind: "artifactRequested", artifact });
    expect(app.projectId).toBe(first);
    expect(app.tabs.active?.id).toBe(artifact.id);
    expect(app.tabs.tabs.filter((t) => t.id === artifact.id)).toHaveLength(1);

    const target = { ...artifact.target, connectionId: "con_unknown" };
    app.handle({ kind: "artifactRequested", artifact: { ...artifact, id: "art_x", target } });
    expect(app.tabs.active?.id).toBe(artifact.id);
  });

  it("goes on with a connection that was asked for in the setup window, in its own project", async () => {
    const { app, transport } = await open("fresh");
    const front = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    const other = app.projectConnections.find((c) => c.id !== app.defaultConnection?.id)!;
    app.handle({ kind: "connectionRequested", connection: other });
    await until(() => app.defaultConnection?.id === other.id);
    expect(app.promptConnection?.id).toBe(other.id);
    // The open tab keeps its own.
    expect(app.tabs.active?.id).toBe(front.id);
    expect(front.artifact.target.connectionId).not.toBe(other.id);

    const second = secondProject(app, transport);
    const added = { ...app.connection("con_other")!, id: "con_added", name: "Added" };
    transport.service.connections = [...transport.service.connections, added];
    app.handle({ kind: "connection", connection: added });
    app.handle({ kind: "connectionRequested", connection: added });
    await until(() => app.projectId === second.id && app.defaultConnection?.id === "con_added");
  });

  it("does not bring a deleted thread back with a list that was asked for before", async () => {
    const { app, transport } = await open("fresh");
    const thread = (await app.threads.list.create())!;
    const listed = () => app.workspace.threads.some((t) => t.id === thread.id);
    const lists = gate(transport, "listThreads");
    lists.close();
    const refresh = app.threads.list.refresh();
    await until(() => lists.seen.length === 1);
    expect(listed()).toBe(true);
    await app.threads.list.delete(thread.id);
    await lists.release();
    await refresh;
    expect(listed()).toBe(false);
  });

  it("keeps late answers in the project they were asked for", async () => {
    const { app, transport } = await open("fresh");
    const other = secondProject(app, transport);
    const first = app.projectId!;
    const threads = gate(transport, "listThreads");
    const created = gate(transport, "createArtifact");
    const newThreads = gate(transport, "createThread");
    created.close();
    newThreads.close();
    threads.close();
    const tab = app.queries.newQueryTab({ sql: "SELECT 'first'" });
    const thread = app.threads.list.create();
    const search = app.threads.list.refresh();
    await until(() => created.seen.length + newThreads.seen.length + threads.seen.length === 3);
    const moved = app.selectProject(other.id);
    await until(() => threads.seen.length === 2);
    await Promise.all([created.release(), newThreads.release(), threads.release(), search]);
    await threads.release();
    await Promise.all([tab, thread, moved]);
    expect(app.projectId).toBe(other.id);
    expect(app.tabs.find((await tab)!.id)).toBeUndefined();
    expect(app.threads.list.items.every((t) => t.projectId === other.id)).toBe(true);
    expect(app.threads.list.activeId).toBeNull();
    threads.open();
    await app.selectProject(first);
    expect(app.tabs.find((await tab)!.id)).toBeDefined();
    expect(app.threads.list.activeId).toBe((await thread)!.id);
  });

  it("puts a slow list of threads into its own project, and only the newest one", async () => {
    const { app, transport } = await open("investigation");
    const other = secondProject(app, transport);
    const first = app.workspace;
    const all = app.threads.list.items.length;
    expect(all).toBeGreaterThan(0);
    const threads = gate(transport, "listThreads");
    threads.close();
    const everything = app.threads.list.refresh();
    await until(() => threads.seen.length === 1);
    app.threads.list.search = "nothing has this title";
    const search = app.threads.list.refresh();
    await until(() => threads.seen.length === 2);
    const moved = app.selectProject(other.id);
    await until(() => threads.seen.length === 3);
    await threads.release(2);
    await threads.release(1);
    await threads.release(0);
    await Promise.all([everything, search, moved]);
    expect(app.threads.list.items).toEqual([]);
    expect(first.threads).toEqual([]);
  });

  it("opens the results of a thread in the thread's project", async () => {
    const { app, transport } = await open("investigation");
    const other = secondProject(app, transport);
    const thread = app.threads.list.items.find((t) =>
      [...transport.service.artifacts.values()].some((a) => a.threadId === t.id),
    )!;
    for (const tab of app.tabs.queryTabs()) await app.queries.closeTab(tab.id);
    app.threads.conversations.conversations.delete(thread.id);
    const artifacts = gate(transport, "openArtifact");
    artifacts.close();
    const opening = app.threads.conversations.open(thread.id);
    await until(() => artifacts.seen.length === 1);
    await app.selectProject(other.id);
    artifacts.open();
    await artifacts.release();
    await opening;
    expect(app.tabs.tabs).toHaveLength(0);
    await app.selectProject(thread.projectId);
    expect(app.tabs.tabs.length).toBeGreaterThan(0);
  });

  it("keeps text, results and a running query while another project is in front", async () => {
    const { app, transport } = await open("fresh", { streamDelayMs: 5 });
    const other = secondProject(app, transport);
    const first = app.projectId!;
    const tab = (await app.queries.newQueryTab({ sql: "SELECT * FROM activity_samples" }))!;
    gate(transport, "updateDraft").fail(lost);
    await app.runner.run(tab);
    tab.setSql("SELECT 'never stored'");
    await app.selectProject(other.id);
    expect(app.tabs.tabs).toHaveLength(0);
    await until(() => tab.activeResult?.status === "ready");
    await app.selectProject(first);
    expect(app.tabs.find(tab.id)).toBe(tab);
    expect(tab.sql).toBe("SELECT 'never stored'");
    expect(tab.activeResult?.rows.loadedCount).toBe(tab.activeResult?.rows.rowCount);
  });

  it("does not open closed tabs again when a project is shown again", async () => {
    const { app, transport } = await open("investigation");
    const other = secondProject(app, transport);
    const first = app.projectId!;
    const closed = app.tabs.activeQuery!.id;
    await app.queries.closeTab(closed);
    const left = app.tabs.tabs.map((t) => t.id);
    await app.selectProject(other.id);
    await app.selectProject(first);
    expect(app.tabs.tabs.map((t) => t.id)).toEqual(left);
  });

  it("starts another project with its own empty lists", async () => {
    const { app, transport } = await open("investigation");
    const other = secondProject(app, transport);
    expect(app.access.grants.length + app.queries.saved.length).toBeGreaterThan(0);
    app.threads.composer.attach(app.tabs.activeQuery!.artifactId);
    gate(transport, "listGrants").fail(lost);
    gate(transport, "listSavedQueries").fail(lost);
    await app.selectProject(other.id);
    expect(app.access.grants).toEqual([]);
    expect(app.queries.saved).toEqual([]);
    expect(app.threads.composer.attachments).toEqual([]);
    expect(app.loadError?.message).toBe(lost.message);
  });

  it("leaves a thread that does not match the search out of the list", async () => {
    const { app } = await open("investigation");
    app.threads.list.search = "nothing has this title";
    await app.threads.list.refresh();
    expect(app.threads.list.items).toHaveLength(0);
    const thread = { id: "thr_new", projectId: app.projectId!, title: "Another", pinned: false };
    app.handle({ kind: "thread", thread: { ...thread, updatedAt: new Date().toISOString() } });
    await settle();
    expect(app.threads.list.items).toHaveLength(0);
  });

  it("ignores tabs and grants of other projects", async () => {
    const { app } = await open("investigation");
    const artifact = app.tabs.activeQuery!.artifact;
    const target = { ...artifact.target, connectionId: "con_elsewhere" };
    for (const tab of app.tabs.tabs) app.tabs.close(tab.id);
    app.handle({ kind: "artifact", artifact: { ...artifact, id: "art_elsewhere", target } });
    expect(app.tabs.tabs).toHaveLength(0);
    const grant = { ...app.access.grants[0]!, id: "gnt_elsewhere", projectId: "prj_elsewhere" };
    app.handle({ kind: "grant", grant });
    expect(app.access.grants.some((g) => g.id === "gnt_elsewhere")).toBe(false);
  });

  it("keeps the rows of a finished query in its tab alone", async () => {
    const { app, transport } = await open("investigation");
    const queries: string[] = [];
    await transport.subscribe((event) => {
      if (event.kind === "query") queries.push(event.event.queryId);
    });
    const tab = app.tabs.activeQuery!;
    await app.runner.run(tab);
    await until(() => tab.activeResult?.status === "ready");
    expect(tab.activeResult?.rows.loadedCount).toBeGreaterThan(0);
    // Nothing follows the run any more: asking for it starts an empty one.
    expect(app.runner.runs.obtain(queries[0]!)).not.toBe(tab.activeResult);
  });

  async function slowTab(app: AppState) {
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    return (await app.queries.newQueryTab({
      connectionId: local.id,
      sql: "SELECT * FROM activity_samples",
    }))!;
  }

  it("stops a query whose tab was closed while it was starting", async () => {
    const { app, transport } = await open("fresh", { streamDelayMs: 20 });
    const runs = gate(transport, "runArtifact");
    const stops = gate(transport, "cancelQuery");
    runs.close();
    const tab = await slowTab(app);
    const run = app.runner.run(tab);
    await until(() => runs.seen.length === 1);
    await app.queries.closeTab(tab.id);
    await runs.release();
    await run;
    expect(stops.seen).toHaveLength(1);
  });

  it("does not ask to stop a query that had already ended when its tab was closed", async () => {
    const { app, transport } = await open("fresh");
    const runs = gate(transport, "runArtifact");
    const stops = gate(transport, "cancelQuery");
    runs.close();
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    const run = app.runner.run(tab);
    await until(() => runs.seen.length === 1);
    // The service has answered and the query has ended. Its events are on their way to the window.
    await until(() =>
      transport.service.artifactOf(tab.artifactId).versions.some((v) => v.result !== null),
    );
    await settle();
    await app.queries.closeTab(tab.id);
    await runs.release();
    await run;
    expect(stops.seen).toHaveLength(0);
  });

  it("remembers Stop pressed before the query had started", async () => {
    const { app, transport } = await open("fresh");
    const runs = gate(transport, "runArtifact");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    const run = app.runner.run(tab);
    expect(tab.busy).toBe(true);
    await app.runner.cancel(tab);
    await run;
    expect(runs.seen).toHaveLength(0);
    expect(tab.busy).toBe(false);
  });
});
