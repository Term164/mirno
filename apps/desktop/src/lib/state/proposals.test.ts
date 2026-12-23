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
