import { describe, expect, it } from "vitest";
import { open } from "../testing/harness";
import { ProposalTab } from "./tabs.svelte";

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
