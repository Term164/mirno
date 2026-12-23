import type { Connection, Proposal } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { fixture } from "../testing/fixtures";
import { sampleTest } from "../testing/review-memory";
import { dumpsFor, testsOf } from "./dump-tests";

const { seed } = fixture("preview");
const change = seed.proposals![0]!;
const find = (id: string): Connection => seed.connections.find((c) => c.id === id)!;
const production = find("con_lumen_production");
const others = seed.connections.filter((c) => c.id !== production.id);
const names = (list: Connection[]) => list.map((c) => c.id);

describe("dumpsFor", () => {
  it("finds the dumps that hold the same kind of database", () => {
    expect(names(dumpsFor(change, production, others))).toEqual(["con_lumen_dump"]);
    const mysql: Connection = { ...production, dialect: "mysql" };
    expect(dumpsFor(change, mysql, others)).toEqual([]);
    const elsewhere: Connection = { ...production, projectId: "prj_other" };
    expect(dumpsFor(change, elsewhere, others)).toEqual([]);
  });

  it("finds none for a change that is not for production, was made, or is a revert", () => {
    const edited: Connection = { ...production, revision: production.revision + 1 };
    expect(dumpsFor(change, edited, others)).toEqual([]);
    expect(dumpsFor(change, find("con_lumen_local"), others)).toEqual([]);
    const made: Proposal = { ...change, state: { kind: "committed", receiptId: "rcp" } };
    expect(dumpsFor(made, production, others)).toEqual([]);
    expect(dumpsFor({ ...change, reverts: "rcp" }, production, others)).toEqual([]);
  });
});

describe("testsOf", () => {
  it("lists the newest first and leaves out what was discarded or belongs elsewhere", () => {
    const test = (id: string, createdAt: string, over: Partial<Proposal> = {}): Proposal => ({
      ...sampleTest().proposal,
      id,
      createdAt,
      ...over,
    });
    const all = [
      change,
      test("old", "2026-12-20T00:00:00Z"),
      test("new", "2026-12-22T00:00:00Z"),
      test("gone", "2026-12-23T00:00:00Z", { state: { kind: "discarded" } }),
      test("other", "2026-12-23T00:00:00Z", { testOf: { proposalId: "x", snapshotAt: null } }),
    ];
    expect(testsOf(change, all).map((p) => p.id)).toEqual(["new", "old"]);
  });
});
