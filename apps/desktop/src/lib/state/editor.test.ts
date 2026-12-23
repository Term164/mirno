import { describe, expect, it } from "vitest";
import { gate, lost, open, secondProject } from "../testing/harness";
import { settle, until } from "../testing/wait";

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
    await settle();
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
    app.threads.composer.text = "First";
    const sending = app.threads.composer.send();
    await until(() => prompts.seen.length === 1);
    app.threads.composer.text = "Second";
    prompts.open();
    await prompts.release();
    await sending;
    expect(app.threads.composer.text).toBe("Second");
    prompts.fail(lost);
    const failing = app.threads.composer.send();
    app.threads.composer.text = "Third";
    await failing;
    expect(app.threads.composer.text).toBe("Second\nThird");
  });

  it("sends to the open thread even when a search hides it", async () => {
    const { app, transport } = await open("investigation");
    const thread = app.threads.threadList.items[0]!;
    await app.threads.store.open(thread.id);
    app.threads.threadList.search = "nothing has this title";
    await app.threads.threadList.refresh();
    const prompts = gate(transport, "sendPrompt");
    app.threads.composer.text = "And last month?";
    await app.threads.composer.send();
    expect(prompts.seen[0]).toMatchObject({ threadId: thread.id });
  });
});
