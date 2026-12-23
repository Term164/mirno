import { MirnoClient, type QueryParam, type Request, type ServiceError } from "@mirno/contracts";
import { afterEach, describe, expect, it } from "vitest";
import { prefs } from "../prefs.svelte";
import { fixture, type FixtureName } from "../testing/fixtures";
import { createMemoryTransport } from "../testing/memory-transport";
import { AppState } from "./app.svelte";
import { ProposalTab, type QueryTab } from "./tabs.svelte";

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
  if (initial.artifactId) await app.queries.focusArtifact(initial.artifactId, null);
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
    const tab = await app.queries.newQueryTab();
    expect(tab?.connectionId).toBe(local.id);
  });

  it("copies to another connection as an unexecuted copy and leaves the original alone", async () => {
    const { app } = await open("investigation");
    const original = app.tabs.activeQuery!;
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    const copy = await app.queries.copyTabTo(original, local.id);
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
    await app.runner.run(tab, "statement");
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
    expect(app.runner.blockReason(tab)).toMatch(/connect/i);
  });

  it("refuses to run when a parameter has no value and prompts instead", async () => {
    const { app } = await open("fresh");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT * FROM accounts WHERE id = ?" }))!;
    await until(() => tab.statementParams.length > 0);
    await app.runner.run(tab, "statement");
    expect(tab.missingBindings).toBe(true);
    expect(tab.running).toBe(false);
  });

  it("cancels a slow query and keeps the rows that arrived", async () => {
    const { app } = await open("fresh", { streamDelayMs: 5 });
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    const tab = (await app.queries.newQueryTab({
      connectionId: local.id,
      sql: "SELECT * FROM activity_samples",
    }))!;
    await app.runner.run(tab, "statement");
    await until(() => tab.running && (tab.activeResult?.rows.loadedCount ?? 0) > 0);
    await app.runner.cancel(tab);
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
    await app.queries.newQueryTab();
    app.threads.composerText = "Which country gained the most signups last week?";
    await app.threads.send();
    await until(() => app.access.cards.some((c) => c.decision === "pending"));
    return { app, transport, card: () => app.access.cards[0]! };
  }

  it("shows the waiting state after Allow and Allowed only when the service says so", async () => {
    const { app, card } = await ask();
    expect(card().confirming).toBe(false);
    const pending = app.access.resolve(card().request.id, true, []);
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
    await app.queries.newQueryTab();
    app.threads.composerText = "signups last week";
    await app.threads.send();
    await until(() => app.access.cards.some((c) => c.decision === "pending"));
    const card = () => app.access.cards[0]!;
    await app.access.resolve(card().request.id, true, []);
    await until(() => card().decision === "denied");
    expect(card().confirming).toBe(false);
  });

  it("denies at once without a waiting state", async () => {
    const { app, card } = await ask();
    await app.access.resolve(card().request.id, false, []);
    expect(card().decision).toBe("denied");
    expect(card().confirming).toBe(false);
  });
});

describe("agent results", () => {
  const ask = async (app: AppState) => {
    app.threads.composerText = "Which country gained the most signups last week?";
    await app.threads.send();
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
    const mine = (await app.queries.newQueryTab({ title: "Mine" }))!;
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
    app.threads.attach(tab.artifactId);
    transport.service.emit({ kind: "connectionRemoved", connectionId: id });
    expect(app.tabs.tabs.some((t) => t.kind === "schema" && t.connectionId === id)).toBe(false);
    expect(app.threads.attachments).not.toContain(tab.artifactId);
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

/** Lets a test hold back the answer to one kind of request. */
function gate(transport: ReturnType<typeof createMemoryTransport>, kind: Request["kind"]) {
  const send = transport.send.bind(transport);
  const waiting: (() => void)[] = [];
  const seen: Request[] = [];
  let fail: ServiceError | null = null;
  let closed = false;
  transport.send = async (request) => {
    if (request.kind !== kind) return send(request);
    seen.push(request);
    if (fail) return { kind: "error", error: fail };
    const answer = await send(request);
    if (closed) await new Promise<void>((resolve) => waiting.push(resolve));
    return answer;
  };
  return {
    seen,
    close: () => (closed = true),
    release: async (index = 0) => {
      await until(() => waiting.length > index);
      waiting.splice(index, 1)[0]?.();
    },
    open: () => (closed = false),
    fail: (error: ServiceError | null) => (fail = error),
  };
}

/** Another project with a copy of the first one's local connection. */
function secondProject(app: AppState, transport: ReturnType<typeof createMemoryTransport>) {
  const local = app.projectConnections.find((c) => c.environment === "local")!;
  const connection = { ...local, id: "con_other", projectId: "prj_other", name: "Other local" };
  const project = {
    ...app.project!,
    id: "prj_other",
    name: "Other",
    defaultConnectionId: connection.id,
  };
  transport.service.connections = [...transport.service.connections, connection];
  transport.service.projects = [...transport.service.projects, project];
  app.projects = [...app.projects, project];
  app.connections.list = [...app.connections.list, connection];
  return project;
}

const lost: ServiceError = { code: "INTERNAL", message: "It was not saved." };

describe("what a person typed", () => {
  it("runs the text on screen, not the text that was analysed before the last edit", async () => {
    const { app, transport } = await open("fresh");
    const runs = gate(transport, "runArtifact");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 100" }))!;
    await until(() => tab.statements.length > 0);
    tab.setSql("SELECT 200");
    await app.runner.run(tab, "statement");
    expect(runs.seen).toMatchObject([{ sql: "SELECT 200" }]);
  });

  it("starts one run when Run is pressed twice", async () => {
    const { app, transport } = await open("fresh");
    const runs = gate(transport, "runArtifact");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    await Promise.all([app.runner.run(tab, "statement"), app.runner.run(tab, "statement")]);
    expect(runs.seen).toHaveLength(1);
  });

  it("saves the last edit before a tab closes", async () => {
    const { app, transport } = await open("fresh");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    tab.setSql("SELECT 1, 'typed just now'");
    await app.queries.closeTab(tab.id);
    expect(app.tabs.find(tab.id)).toBeUndefined();
    expect(transport.service.artifacts.get(tab.artifactId)?.draftSql).toContain("typed just now");
  });

  it("keeps a tab whose text could not be saved, and closes it when asked again", async () => {
    const { app, transport } = await open("fresh");
    const saves = gate(transport, "updateDraft");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    tab.setSql("SELECT 2");
    saves.fail(lost);
    await app.queries.newQueryTab({ sql: "SELECT 9" });
    await app.queries.closeTab(tab.id);
    expect(app.tabs.find(tab.id)).toBe(tab);
    // The reason is shown with the tab, so it has to be in front.
    expect(app.tabs.activeId).toBe(tab.id);
    expect(tab.sql).toBe("SELECT 2");
    expect(tab.saveError?.message).toContain("Close the tab again");
    await app.queries.closeTab(tab.id);
    expect(app.tabs.find(tab.id)).toBeUndefined();
  });

  it("never lets an older save land after a newer one", async () => {
    const { app, transport } = await open("fresh");
    const saves = gate(transport, "updateDraft");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    saves.close();
    tab.setSql("SELECT 2");
    const first = tab.editor.save();
    tab.setSql("SELECT 3");
    const second = tab.rename("Named");
    await until(() => saves.seen.length === 1);
    await new Promise((r) => setTimeout(r, 20));
    expect(saves.seen).toHaveLength(1);
    await saves.release();
    await first;
    await saves.release();
    await second;
    expect(saves.seen.at(-1)).toMatchObject({ sql: "SELECT 3", title: "Named" });
    expect(tab.editor.dirty).toBe(false);
  });

  it("stores what was typed while the tab was being saved to close", async () => {
    const { app, transport } = await open("fresh");
    const saves = gate(transport, "updateDraft");
    const closes = gate(transport, "closeArtifact");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    tab.setSql("SELECT 2");
    saves.close();
    const closing = Promise.all([app.queries.closeTab(tab.id), app.queries.closeTab(tab.id)]);
    await until(() => saves.seen.length === 1);
    tab.setSql("SELECT 3");
    saves.open();
    await saves.release();
    await closing;
    expect(transport.service.artifacts.get(tab.artifactId)?.draftSql).toBe("SELECT 3");
    expect(app.tabs.find(tab.id)).toBeUndefined();
    expect(closes.seen).toHaveLength(1);
  });

  it("stores every project before the window closes, or shows the tab that failed", async () => {
    const { app, transport } = await open("fresh");
    const other = secondProject(app, transport);
    const first = app.projectId!;
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    const saves = gate(transport, "updateDraft");
    saves.fail(lost);
    tab.setSql("SELECT 2");
    await app.selectProject(other.id);
    expect(await app.queries.beforeClose()).toBe(false);
    expect(app.projectId).toBe(first);
    expect(app.tabs.activeId).toBe(tab.id);
    expect(tab.editor.saveError?.message).toContain("Close the window again");
    saves.fail(null);
    expect(await app.queries.beforeClose()).toBe(true);
    expect(transport.service.artifacts.get(tab.artifactId)?.draftSql).toBe("SELECT 2");
  });

  it("lets the window close on the second try when a change cannot be stored", async () => {
    const { app, transport } = await open("fresh");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    gate(transport, "updateDraft").fail(lost);
    tab.setSql("SELECT 2");
    expect(await app.queries.beforeClose()).toBe(false);
    expect(await app.queries.beforeClose()).toBe(true);
    // A new change is asked about again.
    tab.setSql("SELECT 3");
    expect(await app.queries.beforeClose()).toBe(false);
  });

  it("stores unsaved text once the service is back", async () => {
    const { app, transport } = await open("fresh");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    const saves = gate(transport, "updateDraft");
    saves.fail(lost);
    tab.setSql("SELECT 2");
    await tab.editor.save().catch(() => undefined);
    saves.fail(null);
    await app.refetchAfterReconnect();
    expect(transport.service.artifacts.get(tab.artifactId)?.draftSql).toBe("SELECT 2");
    expect(tab.saveError).toBeNull();
  });

  it("leaves a message typed while the last one is sent, and brings an unsent one back", async () => {
    const { app, transport } = await open("fresh");
    const prompts = gate(transport, "sendPrompt");
    prompts.close();
    app.threads.composerText = "First";
    const sending = app.threads.send();
    await until(() => prompts.seen.length === 1);
    app.threads.composerText = "Second";
    prompts.open();
    await prompts.release();
    await sending;
    expect(app.threads.composerText).toBe("Second");
    prompts.fail(lost);
    const failing = app.threads.send();
    app.threads.composerText = "Third";
    await failing;
    expect(app.threads.composerText).toBe("Second\nThird");
  });

  it("sends to the open thread even when a search hides it", async () => {
    const { app, transport } = await open("investigation");
    const thread = app.threads.list[0]!;
    await app.threads.open(thread.id);
    app.threads.search = "nothing has this title";
    await app.threads.refresh();
    const prompts = gate(transport, "sendPrompt");
    app.threads.composerText = "And last month?";
    await app.threads.send();
    expect(prompts.seen[0]).toMatchObject({ threadId: thread.id });
  });
});

describe("a summary for an agent that takes over", () => {
  async function takeOver() {
    const { app, transport } = await open("investigation");
    const thread = app.threads.list.find((t) => transport.service.messages.get(t.id)?.length)!;
    await app.threads.open(thread.id);
    prefs.setProvider("claude-code", null);
    const { summaries } = app.threads;
    await summaries.look(thread.id, "claude-code");
    const send = async (text: string) => {
      const prompts = gate(transport, "sendPrompt");
      app.threads.composerText = text;
      await app.threads.send();
      await until(
        () => app.threads.conversation(thread.id).messages.at(-1)?.outcome === "completed",
      );
      return prompts.seen.at(-1);
    };
    const offer = () => summaries.offer(thread.id, "claude-code");
    return { app, transport, thread, summaries, send, offer };
  }

  afterEach(() => prefs.setProvider("codex", null));

  it("sends nothing along that the person has not opened", async () => {
    const { send, offer } = await takeOver();
    expect(offer()?.draft.answeredBy).toEqual(["Codex"]);
    expect(await send("Go on")).toMatchObject({ providerId: "claude-code", summary: null });
  });

  it("sends the text as the person left it, once", async () => {
    const { app, thread, summaries, send, offer } = await takeOver();
    summaries.review(thread.id, "claude-code");
    expect(offer()?.text).toBe(offer()?.draft.text);
    summaries.write(thread.id, "claude-code", "Only this.");
    await summaries.look(thread.id, "claude-code");
    expect(offer()?.text).toBe("Only this.");
    expect(await send("Go on")).toMatchObject({ summary: "Only this." });
    expect(offer()).toBeNull();
    const asked = app.threads.conversation(thread.id).messages.findLast((m) => m.role === "user");
    expect(asked?.parts.map((p) => p.kind)).toEqual(["summary", "text"]);
    await summaries.look(thread.id, "claude-code");
    expect(offer()).toBeNull();
    expect(await send("More")).toMatchObject({ summary: null });
  });

  it("leaves it out again, and keeps it when the message was not sent", async () => {
    const { app, transport, thread, summaries, offer } = await takeOver();
    summaries.review(thread.id, "claude-code");
    const prompts = gate(transport, "sendPrompt");
    prompts.fail(lost);
    app.threads.composerText = "Go on";
    await app.threads.send();
    expect(offer()?.text).toBe(offer()?.draft.text);
    summaries.leaveOut(thread.id, "claude-code");
    expect(offer()?.text).toBeNull();
  });

  it("is opened again when there is more to tell, but what the person wrote stays", async () => {
    const { transport, thread, summaries, offer } = await takeOver();
    const more = async (id: string) => {
      const messages = transport.service.messages.get(thread.id)!;
      const pair = messages.slice(0, 2).map((m) => ({ ...m, id: `${m.id}-${id}` }));
      transport.service.messages.set(thread.id, [...messages, ...pair]);
      await summaries.look(thread.id, "claude-code");
    };
    summaries.review(thread.id, "claude-code");
    await more("first");
    expect(offer()).toMatchObject({ text: null, isBehind: false });
    summaries.review(thread.id, "claude-code");
    summaries.write(thread.id, "claude-code", "Mine.");
    await more("second");
    expect(offer()).toMatchObject({ text: "Mine.", isBehind: true });
    summaries.review(thread.id, "claude-code");
    expect(offer()).toMatchObject({ text: offer()!.draft.text, isBehind: false });
  });
});

describe("values for placeholders", () => {
  const text = (v: string): QueryParam => ({
    label: "",
    type: "text",
    value: { t: "text", v, truncated: false, bytes: v.length },
  });
  const select = (tab: QueryTab, part: string) => {
    tab.selectionFrom = tab.sql.indexOf(part);
    tab.selectionTo = tab.selectionFrom + part.length;
    tab.cursor = tab.selectionTo;
  };

  it("keeps the values of one statement while another is edited", async () => {
    const { app } = await open("fresh");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT ?, ?; SELECT ?" }))!;
    tab.setParam(0, text("a"));
    tab.setParam(1, text("b"));
    tab.setParam(0, text("c"));
    expect(tab.params.map((p) => p.value)).toMatchObject([{ v: "c" }, { v: "b" }]);
  });

  it("sends a selection with the values of the text it is", async () => {
    const { app, transport } = await open("fresh");
    const runs = gate(transport, "runArtifact");
    const sql = "SELECT id FROM accounts WHERE id = ?;\nSELECT 1;\n";
    const tab = (await app.queries.newQueryTab({ sql }))!;
    tab.setParam(0, text("a"));
    select(tab, "SELECT 1;\n");
    await app.runner.run(tab, "statement");
    expect(runs.seen[0]).toMatchObject({ params: [] });
  });

  it("asks for the whole statement when it is unclear which values a part needs", async () => {
    const { app, transport } = await open("fresh");
    const runs = gate(transport, "runArtifact");
    const sql = "SELECT ? FROM (SELECT id FROM accounts WHERE id = ?)";
    const tab = (await app.queries.newQueryTab({ sql }))!;
    tab.setParam(0, text("a"));
    tab.setParam(1, text("b"));
    select(tab, "SELECT id FROM accounts WHERE id = ?");
    await app.runner.run(tab, "statement");
    expect(runs.seen).toHaveLength(0);
    expect(tab.runError?.message).toContain("Select the whole statement");
  });

  it("does not bring a plan back over a run that started later", async () => {
    const { app, transport } = await open("fresh");
    const plans = gate(transport, "explainArtifact");
    plans.close();
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    const explaining = app.runner.explain(tab);
    await until(() => plans.seen.length === 1);
    await app.runner.run(tab, "statement");
    await plans.release();
    await explaining;
    expect(tab.explain.status).toBe("idle");
  });
});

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
    const thread = app.threads.newThread();
    const search = app.threads.refresh();
    await until(() => created.seen.length + newThreads.seen.length + threads.seen.length === 3);
    const moved = app.selectProject(other.id);
    await until(() => threads.seen.length === 2);
    await Promise.all([created.release(), newThreads.release(), threads.release(), search]);
    await threads.release();
    await Promise.all([tab, thread, moved]);
    expect(app.projectId).toBe(other.id);
    expect(app.tabs.find((await tab)!.id)).toBeUndefined();
    expect(app.threads.list.every((t) => t.projectId === other.id)).toBe(true);
    expect(app.threads.activeId).toBeNull();
    threads.open();
    await app.selectProject(first);
    expect(app.tabs.find((await tab)!.id)).toBeDefined();
    expect(app.threads.activeId).toBe((await thread)!.id);
  });

  it("puts a slow list of threads into its own project, and only the newest one", async () => {
    const { app, transport } = await open("investigation");
    const other = secondProject(app, transport);
    const first = app.workspace;
    const all = app.threads.list.length;
    expect(all).toBeGreaterThan(0);
    const threads = gate(transport, "listThreads");
    threads.close();
    const everything = app.threads.refresh();
    await until(() => threads.seen.length === 1);
    app.threads.search = "nothing has this title";
    const search = app.threads.refresh();
    await until(() => threads.seen.length === 2);
    const moved = app.selectProject(other.id);
    await until(() => threads.seen.length === 3);
    await threads.release(2);
    await threads.release(1);
    await threads.release(0);
    await Promise.all([everything, search, moved]);
    expect(app.threads.list).toEqual([]);
    expect(first.threads).toEqual([]);
  });

  it("opens the results of a thread in the thread's project", async () => {
    const { app, transport } = await open("investigation");
    const other = secondProject(app, transport);
    const thread = app.threads.list.find((t) =>
      [...transport.service.artifacts.values()].some((a) => a.threadId === t.id),
    )!;
    for (const tab of app.tabs.queryTabs()) await app.queries.closeTab(tab.id);
    app.threads.conversations.delete(thread.id);
    const artifacts = gate(transport, "getArtifact");
    artifacts.close();
    const opening = app.threads.open(thread.id);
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
    await app.runner.run(tab, "statement");
    tab.setSql("SELECT 'never stored'");
    await app.selectProject(other.id);
    expect(app.tabs.tabs).toHaveLength(0);
    await until(() => tab.activeResult?.status === "ready");
    await app.selectProject(first);
    expect(app.tabs.find(tab.id)).toBe(tab);
    expect(tab.sql).toBe("SELECT 'never stored'");
    expect(tab.activeResult?.skipped).toBe(false);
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
    app.threads.attach(app.tabs.activeQuery!.artifactId);
    gate(transport, "listGrants").fail(lost);
    gate(transport, "listSavedQueries").fail(lost);
    await app.selectProject(other.id);
    expect(app.access.grants).toEqual([]);
    expect(app.queries.saved).toEqual([]);
    expect(app.threads.attachments).toEqual([]);
    expect(app.loadError?.message).toBe(lost.message);
  });

  it("leaves a thread that does not match the search out of the list", async () => {
    const { app } = await open("investigation");
    app.threads.search = "nothing has this title";
    await app.threads.refresh();
    expect(app.threads.list).toHaveLength(0);
    const thread = { id: "thr_new", projectId: app.projectId!, title: "Another", pinned: false };
    app.handle({ kind: "thread", thread: { ...thread, updatedAt: new Date().toISOString() } });
    await new Promise((r) => setTimeout(r, 20));
    expect(app.threads.list).toHaveLength(0);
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
    const { app } = await open("investigation");
    const tab = app.tabs.activeQuery!;
    await app.runner.run(tab, "statement");
    await until(() => tab.activeResult?.status === "ready");
    expect(tab.activeResult?.rows.loadedCount).toBeGreaterThan(0);
    expect(app.runner.runs.held).toBe(0);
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
    const run = app.runner.run(tab, "statement");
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
    const run = app.runner.run(tab, "statement");
    await until(() => runs.seen.length === 1);
    await app.queries.closeTab(tab.id);
    await runs.release();
    await run;
    expect(stops.seen).toHaveLength(0);
  });

  it("remembers Stop pressed before the query had started", async () => {
    const { app, transport } = await open("fresh");
    const runs = gate(transport, "runArtifact");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    const run = app.runner.run(tab, "statement");
    expect(tab.running).toBe(true);
    await app.runner.cancel(tab);
    await run;
    expect(runs.seen).toHaveLength(0);
    expect(tab.running).toBe(false);
  });
});

describe("after the link to the service came back", () => {
  it("loads the open conversations again and ends a turn that is over", async () => {
    const { app, transport } = await open("investigation");
    const thread = app.threads.list[0]!;
    await app.threads.open(thread.id);
    const conversation = app.threads.conversations.get(thread.id)!;
    const stored = transport.service.messages.get(thread.id)!;
    const missed = { ...stored[0]!, id: "msg_missed", role: "agent" as const };
    conversation.apply({
      kind: "turnStarted",
      turnId: "turn_missed",
      threadId: thread.id,
      messageId: missed.id,
      providerId: "codex",
      question: stored[0]!,
    });
    expect(conversation.running).toBe(true);
    transport.service.messages.set(thread.id, [
      ...stored,
      { ...missed, parts: [{ kind: "text", text: "Said while away." }] },
    ]);
    await app.refetchAfterReconnect();
    expect(conversation.running).toBe(false);
    expect(conversation.messages.at(-1)).toMatchObject({
      id: missed.id,
      streaming: false,
      parts: [{ kind: "text", text: "Said while away." }],
    });
  });

  it("fetches once when the link is up again, which it reaches through connecting", async () => {
    const { app, transport } = await open("fresh");
    const boots = gate(transport, "bootstrap");
    app.linkChanged("connected");
    expect(boots.seen).toHaveLength(0);
    for (const state of ["disconnected", "connecting", "disconnected", "connecting"] as const)
      app.linkChanged(state);
    expect(boots.seen).toHaveLength(0);
    app.linkChanged("connected");
    await until(() => boots.seen.length === 1);
    app.linkChanged("connecting");
    app.linkChanged("connected");
    expect(boots.seen).toHaveLength(1);
  });

  it("stops a query whose events were missed, and says what happened", async () => {
    const { app, transport } = await open("fresh", { streamDelayMs: 10_000 });
    const stops = gate(transport, "cancelQuery");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    await app.runner.run(tab, "statement");
    const queryId = tab.runningQueryId;
    expect(queryId).not.toBeNull();
    await app.refetchAfterReconnect();
    expect(tab.running).toBe(false);
    expect(tab.activeResult).toMatchObject({
      status: "failed",
      error: { code: "DISCONNECTED", nextAction: "runAgain" },
    });
    expect(stops.seen).toEqual([{ kind: "cancelQuery", queryId }]);
    expect(app.runner.runs.held).toBe(0);
  });

  it("shows the result of a query that finished while the link was down", async () => {
    const { app, transport } = await open("fresh");
    const stops = gate(transport, "cancelQuery");
    const { emit } = transport.service;
    // The link is down for events only, so the run itself reaches the service.
    transport.service.emit = (event) => {
      if (event.kind !== "query" || event.event.kind === "started")
        emit.call(transport.service, event);
    };
    const tab = (await app.queries.newQueryTab({ sql: "SELECT 1" }))!;
    await app.runner.run(tab, "statement");
    expect(tab.running).toBe(true);
    const stored = () => transport.service.artifacts.get(tab.artifactId)?.versions.at(-1)?.result;
    await until(() => stored() != null);
    await app.refetchAfterReconnect();
    expect(tab.running).toBe(false);
    await until(() => tab.activeResult?.status === "ready");
    expect(stops.seen).toHaveLength(0);
  });

  it("does not fetch a thread that was never opened", async () => {
    const { app, transport } = await open("investigation");
    const requests: string[] = [];
    const send = transport.send.bind(transport);
    transport.send = (request) => {
      requests.push(request.kind);
      return send(request);
    };
    await app.refetchAfterReconnect();
    expect(requests).not.toContain("getThread");
  });
});

describe("the connection a question is about", () => {
  it("is the one of the tab in front, and the default while a proposal is", async () => {
    const { app } = await open("investigation");
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    const production = app.projectConnections.find((c) => c.environment === "production")!;
    await app.setDefaultConnection(local.id);
    expect(app.promptConnection?.id).toBe(production.id);
    app.tabs.open(new ProposalTab("prop_1"));
    expect(app.promptConnection?.id).toBe(local.id);
  });
});
