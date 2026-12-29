import type { Request } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { open } from "../testing/harness";
import { ProposalTab, SchemaTab } from "./tabs.svelte";

describe("the connection a question is about", () => {
  it("is the one of the tab in front, also when that tab is a change or a schema", async () => {
    const { app } = await open("preview");
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    const proposal = app.proposals.find("prp_accounts")!;
    const target = app.connection(proposal.target.connectionId)!;
    expect(target.id).not.toBe(local.id);
    await app.chooseConnection(local.id);

    app.tabs.open(new ProposalTab(proposal.id));
    expect(app.connection(app.tabs.active!.connectionOf(app.tabLookup))?.id).toBe(target.id);
    expect(app.promptConnection?.id).toBe(target.id);

    app.tabs.open(new SchemaTab(target.id));
    expect(app.promptConnection?.id).toBe(target.id);
  });

  it("is the default for new tabs when the change in front is not known", async () => {
    const { app } = await open("investigation");
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    const production = app.projectConnections.find((c) => c.environment === "production")!;
    expect(app.promptConnection?.id).toBe(production.id);
    await app.chooseConnection(local.id);
    app.tabs.open(new ProposalTab("prop_1"));
    expect(app.promptConnection?.id).toBe(local.id);
  });

  it("is the one a person picks, until another tab comes to the front", async () => {
    const { app } = await open("preview");
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    const proposal = app.proposals.find("prp_accounts")!;
    const target = proposal.target.connectionId;
    app.tabs.open(new ProposalTab(proposal.id));
    const first = app.tabs.active!;
    expect(app.promptConnection?.id).toBe(target);

    await app.chooseConnection(local.id);
    expect(app.promptConnection?.id).toBe(local.id);
    expect(app.defaultConnection?.id).toBe(local.id);
    // The tab itself keeps its target.
    expect(app.tabs.active!.connectionOf(app.tabLookup)).toBe(target);

    app.tabs.open(new SchemaTab(target));
    expect(app.promptConnection?.id).toBe(target);
    app.tabs.activeId = first.id;
    expect(app.promptConnection?.id).toBe(target);
  });

  it("stays what it was when a pick could not be stored", async () => {
    const { app, transport } = await open("preview");
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    const proposal = app.proposals.find("prp_accounts")!;
    app.tabs.open(new ProposalTab(proposal.id));
    const before = app.defaultConnection?.id;
    const send = transport.send.bind(transport);
    transport.send = (request) =>
      request.kind === "setDefaultConnection" ? Promise.reject(new Error("no")) : send(request);
    await app.chooseConnection(local.id);
    expect(app.defaultConnection?.id).toBe(before);
    expect(app.promptConnection?.id).toBe(proposal.target.connectionId);
    expect(app.railError).not.toBeNull();
  });

  it("sends the message to the connection the pane names", async () => {
    const { app, transport } = await open("preview");
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    const proposal = app.proposals.find("prp_accounts")!;
    await app.chooseConnection(local.id);
    app.tabs.open(new ProposalTab(proposal.id));
    const sent: Request[] = [];
    const send = transport.send.bind(transport);
    transport.send = async (request) => {
      sent.push(request);
      return send(request);
    };
    app.threads.composer.text = "How many accounts are active?";
    await app.threads.composer.send();
    const prompt = sent.find((request) => request.kind === "sendPrompt");
    expect(prompt?.connectionId).toBe(proposal.target.connectionId);
    expect(app.promptConnection?.id).toBe(prompt?.connectionId);
  });
});
