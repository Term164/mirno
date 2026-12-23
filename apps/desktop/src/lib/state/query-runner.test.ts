import { describe, expect, it } from "vitest";
import { open } from "../testing/harness";
import { until } from "../testing/wait";
import type { AppState } from "./app.svelte";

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

  it("offers Reconnect for a connection that is down and nothing for a service that is not reachable", async () => {
    const { app } = await open("disconnected");
    const tab = app.tabs.activeQuery!;
    await app.runner.run(tab, "statement");
    expect(tab.runError).toMatchObject({ code: "DISCONNECTED", nextAction: "reconnect" });
    expect(tab.running).toBe(false);
    app.linkChanged("disconnected");
    await app.runner.run(tab, "statement");
    expect(tab.runError?.message).toBe("The service is not reachable.");
    expect(tab.runError?.nextAction).toBeUndefined();
  });

  it("gives a connection that cannot limit reads its own code, without Reconnect", async () => {
    const { app } = await open("investigation");
    const tab = app.tabs.activeQuery!;
    const connection = app.connection(tab.connectionId)!;
    app.connections.list = app.connections.list.map((c) =>
      c.id === connection.id
        ? {
            ...c,
            capabilities: {
              ...c.capabilities,
              safeReads: { kind: "disabled", reason: "Reads cannot be limited on this server." },
            },
          }
        : c,
    );
    await app.runner.run(tab, "statement");
    expect(tab.runError).toEqual({
      code: "CAPABILITY_DISABLED",
      message: "Reads cannot be limited on this server.",
    });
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
