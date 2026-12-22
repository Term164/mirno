import type { Connection, NextAction } from "@mirno/contracts";
import { describe, expect, it, vi } from "vitest";
import { noticeActionsFor, type ResultActionContext } from "./result-actions";

function context() {
  const calls = {
    run: vi.fn(),
    runVersionAgain: vi.fn(),
    connect: vi.fn(),
    focus: vi.fn(),
    copyTabTo: vi.fn(),
    openSettings: vi.fn(),
  };
  const tab = {
    activeVersion: null as number | null,
    connectionId: "con_1",
    missingBindings: false,
    focus: { request: calls.focus },
  };
  const ctx = {
    app: {
      runner: { run: calls.run, runVersionAgain: calls.runVersionAgain },
      connections: { connect: calls.connect },
      queries: { copyTabTo: calls.copyTabTo },
    },
    ui: { openSettings: calls.openSettings },
    tab,
    connection: { id: "con_1" } as Connection,
  } as unknown as ResultActionContext;
  return { ctx, tab, calls };
}

describe("notice actions", () => {
  it("offer nothing without an action or for one the window cannot do", () => {
    const { ctx } = context();
    expect(noticeActionsFor(ctx, undefined)).toEqual([]);
    expect(noticeActionsFor(ctx, "somethingNew" as NextAction)).toEqual([]);
  });

  it("run again on the open version when there is one, else run the tab", () => {
    const { ctx, tab, calls } = context();
    noticeActionsFor(ctx, "retry")[0]?.onclick();
    expect(calls.run).toHaveBeenCalledWith(tab);
    tab.activeVersion = 3;
    noticeActionsFor(ctx, "runAgain")[0]?.onclick();
    expect(calls.runVersionAgain).toHaveBeenCalledWith(tab, 3);
  });

  it("reconnect only when the connection is known", () => {
    const { ctx, calls } = context();
    noticeActionsFor(ctx, "reconnect")[0]?.onclick();
    expect(calls.connect).toHaveBeenCalledWith("con_1");
    expect(noticeActionsFor({ ...ctx, connection: null }, "reconnect")).toEqual([]);
  });

  it("send the person to the editor, the parameters, a copy or the provider settings", () => {
    const { ctx, tab, calls } = context();
    noticeActionsFor(ctx, "editSql")[0]?.onclick();
    expect(calls.focus).toHaveBeenCalled();
    noticeActionsFor(ctx, "fillBindings")[0]?.onclick();
    expect(tab.missingBindings).toBe(true);
    noticeActionsFor(ctx, "copyToCurrentRevision")[0]?.onclick();
    expect(calls.copyTabTo).toHaveBeenCalledWith(tab, "con_1");
    noticeActionsFor(ctx, "openProviderSetup")[0]?.onclick();
    expect(calls.openSettings).toHaveBeenCalledWith("providers");
  });
});
