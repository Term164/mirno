import { type QueryParam } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { gate, open } from "../testing/harness";
import { until } from "../testing/wait";
import { type QueryTab } from "./tabs.svelte";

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
