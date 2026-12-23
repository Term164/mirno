import { MirnoClient } from "@mirno/contracts";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fixture, type FixtureName } from "../testing/fixtures";
import { createMemoryTransport } from "../testing/memory-transport";
import { AppState } from "./app.svelte";

const apps: AppState[] = [];

async function started(name: FixtureName, confirmChoice: "allow" | "cancel" = "allow") {
  const transport = createMemoryTransport(fixture(name).seed, { confirmDelayMs: 0, confirmChoice });
  const app = new AppState(new MirnoClient(transport));
  const shown: unknown[] = [];
  app.pageOpener = (surface, target) => shown.push([surface, target]) > 0;
  apps.push(app);
  await app.start();
  return { app, service: transport.service, shown };
}

/** A tab with the complete rows of one query. */
async function ran(app: AppState, sql: string) {
  const tab = (await app.queries.newQueryTab({ sql }))!;
  await app.runner.run(tab);
  await vi.waitUntil(() => tab.activeResult?.status === "ready");
  return { tab, result: tab.activeResult! };
}

afterEach(() => {
  for (const app of apps.splice(0)) app.dispose();
});

describe("proposals", () => {
  it("opens the review window for one proposal, after the service agreed", async () => {
    const { app, shown } = await started("preview");
    await app.proposals.openReview("prp_accounts");
    expect(shown).toEqual([["review", { proposalId: "prp_accounts" }]]);
    await app.proposals.openReview("missing");
    expect(shown).toHaveLength(1);
    expect(app.railError?.code).toBe("NOT_FOUND");
  });

  it("tests a change on a dump: a new proposal, its review, and no preview left for production", async () => {
    const { app, shown } = await started("preview");
    await app.proposals.testOnDump("prp_accounts", "con_lumen_dump");
    const test = app.proposals.list.find((p) => p.testOf?.proposalId === "prp_accounts")!;
    expect(test).toMatchObject({
      target: { connectionId: "con_lumen_dump" },
      state: { kind: "draft" },
    });
    expect(app.tabs.active).toMatchObject({ kind: "proposal", proposalId: test.id });
    expect(shown).toEqual([["review", { proposalId: test.id }]]);
    expect(app.proposals.find("prp_accounts")?.state.kind).toBe("expired");
    // The open test is used again, and a double click asks once.
    const twice = [1, 2].map(() => app.proposals.testOnDump("prp_accounts", "con_lumen_dump"));
    await Promise.all(twice);
    expect(app.proposals.list.filter((p) => p.testOf)).toHaveLength(1);
    expect(shown).toHaveLength(2);
    await app.proposals.testOnDump("prp_accounts", "con_lumen_sandbox");
    expect(app.railError?.code).toBe("INVALID_REQUEST");
  });

  it("keeps a statement a person wrote as a draft and shows it", async () => {
    const { app } = await started("fresh");
    const tab = (await app.queries.newQueryTab({ sql: "UPDATE accounts SET name = 'x'" }))!;
    await app.proposals.propose(tab);
    expect(app.tabs.active?.kind).toBe("proposal");
    expect(app.proposals.list[0]).toMatchObject({
      actor: { kind: "person" },
      state: { kind: "draft" },
      proposedSql: "UPDATE accounts SET name = 'x'",
    });
  });

  it("proposes what is in the editor, also right after typing", async () => {
    const { app } = await started("fresh");
    const tab = (await app.queries.newQueryTab({ sql: "UPDATE accounts SET name = 'old'" }))!;
    await vi.waitUntil(() => tab.writeAtCaret !== null);
    tab.setSql("UPDATE accounts SET name = 'new'");
    await app.proposals.propose(tab);
    expect(app.proposals.list[0]).toMatchObject({
      title: "UPDATE accounts SET name = 'new'",
      proposedSql: "UPDATE accounts SET name = 'new'",
    });

    tab.setSql("SELECT 1");
    await app.proposals.propose(tab);
    expect(app.proposals.list).toHaveLength(1);
    expect(app.railError?.message).toMatch(/changes nothing/);
  });

  it("drafts edited cells as one change and lets go of them", async () => {
    const { app } = await started("fresh");
    const { tab, result } = await ran(app, "SELECT id, country FROM accounts");
    await app.proposals.checkEditing(result);
    expect(result.editing?.kind).toBe("editable");
    const country = result.columns.findIndex((c) => c.name === "country");
    result.edits.set(0, country, "O'Land", result.rows.rowAt(0)![country]!);
    await app.proposals.proposeEdits(result);
    expect(app.tabs.active?.kind).toBe("proposal");
    expect(app.proposals.list[0]).toMatchObject({
      title: "Change country in accounts",
      intent: "Edited by hand in a result: 1 cell in 1 row.",
      state: { kind: "draft" },
    });
    expect(app.proposals.list[0]?.proposedSql).toContain("'O''Land'");
    expect(result.edits.count).toBe(0);
    expect(await tab.requestClose()).toBe("closed");
  });

  it("keeps the edits and says why when the service refuses them", async () => {
    const { app, service } = await started("fresh");
    const { result } = await ran(app, "SELECT id, status FROM accounts");
    const status = result.columns.findIndex((c) => c.name === "status");
    result.edits.set(0, status, null, result.rows.rowAt(0)![status]!);
    await app.proposals.proposeEdits(result);
    expect(result.editError?.message).toMatch(/Row 1, status: .*NULL/);
    service.expire(result.resultId!);
    await app.proposals.proposeEdits(result);
    expect(result.editError?.code).toBe("RESULT_EXPIRED");
    expect(result.edits.count).toBe(1);
    expect(app.proposals.list).toHaveLength(0);
    result.discardEdits();
    expect([result.edits.count, result.editError]).toEqual([0, null]);
  });

  it("asks again whether cells can be edited after it could not find out", async () => {
    const { app } = await started("fresh");
    const { result } = await ran(app, "SELECT id, country FROM accounts");
    const request = vi.spyOn(app.client, "request").mockRejectedValueOnce(new Error("lost"));
    await app.proposals.checkEditing(result);
    expect(result.editing?.kind).toBe("readOnly");
    await app.proposals.checkEditing(result);
    expect(result.editing?.kind).toBe("editable");
    await app.proposals.checkEditing(result);
    expect(request).toHaveBeenCalledTimes(2);
  });

  it("says which version has edited cells after the query ran again", async () => {
    const { app } = await started("fresh");
    const { tab, result } = await ran(app, "SELECT id, country FROM accounts");
    result.edits.set(0, 1, "Elsewhere", { t: "null" });
    await app.runner.run(tab);
    await vi.waitUntil(() => tab.activeVersion === 2 && tab.activeResult?.status === "ready");
    expect(tab.editedVersions).toEqual([{ version: 1, text: "1 edited cell in 1 row" }]);
    app.runner.selectVersion(tab, 1);
    expect(tab.activeResult).toBe(result);
  });

  it("asks before a tab or the window closes over edits, and again after another edit", async () => {
    const { app } = await started("fresh");
    const { tab, result } = await ran(app, "SELECT id, country FROM accounts");
    const edit = (row: number) => result.edits.set(row, 1, "Elsewhere", { t: "null" });
    edit(0);
    expect(await tab.requestClose()).toBe("kept");
    expect(tab.closeProblem).toBe(
      "Not proposed yet: 1 edited cell in 1 row of version 1. Close the tab again to drop this.",
    );
    edit(1);
    expect(tab.closeProblem).toBeNull();
    expect(await app.queries.beforeClose()).toBe(false);
    expect(tab.closeProblem).toContain("Close the window again");
    expect(await app.queries.beforeClose()).toBe(true);
    result.discardEdits();
    expect(tab.closeProblem).toBeNull();
    expect(await tab.requestClose()).toBe("closed");
  });

  it("drafts a revert of its own and leaves the receipt as it is", async () => {
    const { app } = await started("receipt");
    const before = app.proposals.receipts[0];
    await app.proposals.revert("rcp_saved");
    const revert = app.proposals.list.find((p) => p.reverts === "rcp_saved");
    expect(revert?.state.kind).toBe("draft");
    expect(app.proposals.receipts[0]).toEqual(before);
    expect(app.proposals.working).toBeNull();
  });

  it("checks an unknown outcome without deciding it, and a person decides", async () => {
    const { app } = await started("unknown-outcome");
    const receipt = () => app.proposals.receipts[0]!;
    await app.proposals.checkOutcome("rcp_unknown");
    expect(receipt()).toMatchObject({ state: "unknown", evidence: { newValues: 3 } });
    await app.proposals.settle("rcp_unknown", true);
    expect(receipt()).toMatchObject({ state: "committed", evidence: null });
  });

  it("changes nothing when the person says no in the system dialog", async () => {
    const { app } = await started("unknown-outcome", "cancel");
    await app.proposals.settle("rcp_unknown", true);
    expect(app.railError?.code).toBe("PERMISSION_DENIED");
    await app.proposals.forget("rcp_unknown");
    expect(app.proposals.receipts[0]).toMatchObject({
      state: "unknown",
      recovery: { kind: "revert" },
    });
  });
});
