import { describe, expect, it } from "vitest";
import { open } from "../testing/harness";
import { until } from "../testing/wait";
import type { AppState } from "./app.svelte";

describe("running queries", () => {
  it("names the target in the run label and streams rows to ready", async () => {
    const { app } = await open("investigation");
    const tab = app.tabs.activeQuery!;
    await app.runner.run(tab);
    await until(
      () =>
        tab.activeResult?.status === "ready" && tab.activeVersion === tab.versions.at(-1)?.version,
    );
    expect(tab.activeResult?.rows.rowCount).toBe(3);
    expect(tab.runError).toBeNull();
  });

  it("asks the service for a value in full, by its row in the result and its column", async () => {
    const { app } = await open("investigation");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT * FROM core.ledger_entries" }))!;
    await app.runner.run(tab);
    await until(() => tab.activeResult?.rows.rowAt(3) !== undefined);
    const result = tab.activeResult!;
    const memo = result.columns.findIndex((column) => column.name === "memo");
    expect(result.rows.rowAt(3)?.[memo]).toMatchObject({ truncated: true });
    await expect(app.runner.fullValue(result, 3, memo)).rejects.toThrow(/too long to show/);
    await expect(app.runner.fullValue(result, 0, memo)).rejects.toThrow(/not cut off/);
  });

  it("blocks a run with a reason when the connection is down", async () => {
    const { app } = await open("disconnected");
    const tab = app.tabs.activeQuery!;
    expect(app.runner.blockReason(tab)).toMatch(/connect/i);
  });

  it("offers Reconnect for a connection that is down and nothing for a service that is not reachable", async () => {
    const { app } = await open("disconnected");
    const tab = app.tabs.activeQuery!;
    await app.runner.run(tab);
    expect(tab.runError).toMatchObject({ code: "DISCONNECTED", nextAction: "reconnect" });
    expect(tab.busy).toBe(false);
    app.linkChanged("disconnected");
    await app.runner.run(tab);
    expect(tab.runError?.message).toBe("The service is not reachable.");
    expect(tab.runError?.nextAction).toBeUndefined();
  });

  it("runs a person's query with an account that agents may not use", async () => {
    const { app } = await open("investigation");
    const tab = app.tabs.activeQuery!;
    app.connections.list = app.connections.list.map((c) =>
      c.id === tab.connectionId
        ? {
            ...c,
            capabilities: {
              ...c.capabilities,
              safeReads: { kind: "disabled", reason: "This account can change data." },
            },
          }
        : c,
    );
    await app.runner.run(tab);
    expect(tab.runError).toBeNull();
    await until(() => !tab.busy);
    expect(tab.activeResult?.status).toBe("ready");
  });

  it("refuses to run when a parameter has no value and prompts instead", async () => {
    const { app } = await open("fresh");
    const tab = (await app.queries.newQueryTab({ sql: "SELECT * FROM accounts WHERE id = ?" }))!;
    await until(() => tab.statementParams.length > 0);
    await app.runner.run(tab);
    expect(tab.missingBindings).toBe(true);
    expect(tab.busy).toBe(false);
  });

  it("cancels a slow query and keeps the rows that arrived", async () => {
    const { app } = await open("fresh", { streamDelayMs: 5 });
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    const tab = (await app.queries.newQueryTab({
      connectionId: local.id,
      sql: "SELECT * FROM activity_samples",
    }))!;
    await app.runner.run(tab);
    await until(() => tab.busy && (tab.activeResult?.rows.loadedCount ?? 0) > 0);
    await app.runner.cancel(tab);
    await until(() => tab.activeResult?.status === "cancelled");
    expect(tab.busy).toBe(false);
    expect(tab.activeResult!.rows.loadedCount).toBeGreaterThan(0);
  });
});

describe("agent results", () => {
  const ask = async (app: AppState) => {
    app.threads.composer.text = "Which country gained the most signups last week?";
    await app.threads.composer.send();
  };

  it("waits behind the conversation, and opens on its chart when asked to", async () => {
    const { app } = await open("fresh");
    expect(app.tabs.tabs).toHaveLength(0);
    await ask(app);
    await until(() => app.tabs.queryTabs()[0]?.active?.chart != null);
    const tab = app.tabs.queryTabs()[0]!;
    expect(app.tabs.active).toBeNull();
    expect(tab.unseen).toBe(true);
    await app.queries.focusArtifact(tab.artifactId, null);
    expect(app.tabs.active).toBe(tab);
    expect(tab.unseen).toBe(false);
    expect(tab.view).toBe("chart");
    expect(tab.folded).toBe(true);
  });

  it("leaves the editor open when a result is opened again", async () => {
    const { app } = await open("fresh");
    await ask(app);
    await until(() => app.tabs.queryTabs().length > 0);
    const tab = app.tabs.queryTabs()[0]!;
    await app.queries.focusArtifact(tab.artifactId, null);
    tab.editSql();
    app.tabs.hide();
    await app.queries.focusArtifact(tab.artifactId, null);
    expect(tab.folded).toBe(false);
  });

  it("opens by itself where no agent can be asked and nothing else is open", async () => {
    const { app } = await open("fresh");
    app.providers.list = app.providers.list.map((provider) => ({
      ...provider,
      status: { kind: "notInstalled" },
    }));
    const { artifact } = (await app.queries.newQueryTab({ title: "From a program" }))!;
    app.tabs.close(artifact.id);
    app.handle({ kind: "artifact", artifact });
    expect(app.tabs.activeId).toBe(artifact.id);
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

describe("other rows of a table", () => {
  const FIRST = 'SELECT * FROM "accounts" ORDER BY "id" LIMIT 500';

  async function shown() {
    const { app } = await open("fresh");
    const tab = (await app.queries.newQueryTab({ sql: FIRST }))!;
    await app.runner.run(tab);
    await until(() => tab.activeResult?.status === "ready");
    return { app, tab, version: tab.active!.version };
  }

  it("keeps the rows in view until the others are here", async () => {
    const { app, tab, version } = await shown();
    const next = `${FIRST} OFFSET 500`;
    const asked = app.runner.replaceRows(tab, { sql: next, params: [] });
    expect(tab.shown?.version).toBe(version);
    expect(tab.shownResult?.status).toBe("ready");
    await asked;
    await until(() => !tab.busy && tab.replacing === null);
    expect(tab.shown?.version).toBe(version + 1);
    expect(tab.sql).toBe(next);
  });

  it("goes back to them with the reason when the others do not come", async () => {
    const { app, tab, version } = await shown();
    await app.runner.replaceRows(tab, { sql: "SELECT * FROM missing", params: [] });
    await until(() => !tab.busy && tab.replacing === null);
    expect(tab.runError?.message).toBeTruthy();
    expect(tab.sql).toBe(FIRST);
    expect(tab.shown?.version).toBe(version);
    expect(tab.shownResult?.status).toBe("ready");
  });

  it("goes back to them when the person stops the read", async () => {
    const { app, tab, version } = await shown();
    await app.runner.replaceRows(tab, { sql: "SELECT * FROM activity_samples", params: [] });
    expect(tab.busy).toBe(true);
    expect(tab.shown?.version).toBe(version);
    await app.runner.cancel(tab);
    await until(() => !tab.busy && tab.replacing === null);
    expect(tab.sql).toBe(FIRST);
    expect(tab.shown?.version).toBe(version);
    expect(tab.runError).toBeNull();
  });

  it("keeps edited cells in view, and says what to do with them first", async () => {
    const { app, tab, version } = await shown();
    const { cells } = tab.activeResult!;
    cells.edits.set(0, 1, "New", { t: "null" });
    await app.runner.replaceRows(tab, { sql: `${FIRST} OFFSET 500`, params: [] });
    expect(tab.shown?.version).toBe(version);
    expect(tab.sql).toBe(FIRST);
    expect(cells.error?.message).toMatch(/discard the edited cells first/);
    cells.discard();
    await app.runner.replaceRows(tab, { sql: `${FIRST} OFFSET 500`, params: [] });
    await until(() => tab.replacing === null && !tab.busy);
    expect(tab.shown?.version).toBe(version + 1);
  });

  it("asks for nothing while a read is running", async () => {
    const { app, tab } = await shown();
    await app.runner.replaceRows(tab, { sql: "SELECT * FROM activity_samples", params: [] });
    await app.runner.replaceRows(tab, { sql: "SELECT 1", params: [] });
    expect(tab.sql).toBe("SELECT * FROM activity_samples");
    await app.runner.cancel(tab);
  });
});
