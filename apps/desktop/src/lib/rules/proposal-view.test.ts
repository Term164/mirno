import type { Connection, Proposal, ProposalState, Receipt } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { copyTargets, meantFor, proposalCard, showsProposedSql } from "./proposal-view";

const connection = (id: string) => ({ id, name: `Name of ${id}` }) as Connection;
const proposal = (over: Partial<Proposal> = {}): Proposal =>
  ({
    id: "prp_1",
    reverts: null,
    testOf: null,
    state: { kind: "draft" },
    target: { connectionId: "con_a" },
    ...over,
  }) as Proposal;
const saved = {} as Receipt;
const previewed = { kind: "previewed" } as ProposalState;
const draft = { kind: "draft" } as ProposalState;
const here = { connection: true, project: true };

describe("which card a proposal shows", () => {
  it("is the removed notice when its connection is gone, whatever the state", () => {
    expect(proposalCard(previewed, null, { ...here, connection: false })).toBe("removed");
  });

  it("is the preview while previewed, and needs a project for it", () => {
    expect(proposalCard(previewed, null, here)).toBe("review");
    expect(proposalCard(previewed, null, { ...here, project: false })).toBe("notice");
  });

  it("is the receipt once there is one, else a notice", () => {
    expect(proposalCard(draft, saved, here)).toBe("receipt");
    expect(proposalCard(draft, null, here)).toBe("notice");
  });

  it("shows the SQL apart unless the preview carries it", () => {
    expect(showsProposedSql(true, previewed)).toBe(false);
    expect(showsProposedSql(true, draft)).toBe(true);
    expect(showsProposedSql(false, previewed)).toBe(true);
  });
});

describe("where a change can be copied to", () => {
  const [one, two] = [connection("con_b"), connection("con_c")] as [Connection, Connection];

  it("leaves out the dumps that take a test instead", () => {
    expect(copyTargets(proposal(), null, [one, two], [one])).toEqual([two]);
  });

  it("is nowhere for a test, a revert, a change that ran or one that was discarded", () => {
    const none = (p: Proposal, receipt: Receipt | null = null) =>
      copyTargets(p, receipt, [one], []);
    expect(none(proposal({ testOf: {} as Proposal["testOf"] }))).toEqual([]);
    expect(none(proposal({ reverts: "rcp_1" as Proposal["reverts"] }))).toEqual([]);
    expect(none(proposal(), saved)).toEqual([]);
    expect(none(proposal({ state: { kind: "discarded" } }))).toEqual([]);
  });
});

describe("where the change of a test is for", () => {
  const change = proposal({ id: "prp_change" as Proposal["id"] });
  const lookup = {
    proposal: (id: string) => (id === "prp_change" ? change : null),
    connection: (id: string) => (id === "con_a" ? connection("con_a") : null),
  };
  const test = (id: string) =>
    proposal({ testOf: { proposalId: id } as unknown as Proposal["testOf"] });

  it("names the connection of that change", () => {
    expect(meantFor(test("prp_change"), lookup)).toBe("Name of con_a");
  });

  it("is nothing for a change that is not a test, or not in the list", () => {
    expect(meantFor(proposal(), lookup)).toBeUndefined();
    expect(meantFor(test("prp_other"), lookup)).toBeUndefined();
  });
});
