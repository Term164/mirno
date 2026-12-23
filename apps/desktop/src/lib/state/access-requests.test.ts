import { describe, expect, it } from "vitest";
import { open } from "../testing/harness";
import { until } from "../testing/wait";

describe("access requests", () => {
  async function ask() {
    const { app, transport } = await open("fresh", { confirmDelayMs: 40 });
    const production = app.projectConnections.find((c) => c.environment === "production")!;
    await app.setDefaultConnection(production.id);
    await app.queries.newQueryTab();
    app.threads.composer.text = "Which country gained the most signups last week?";
    await app.threads.composer.send();
    await until(() => app.access.cards.some((c) => c.decision === "pending"));
    return { app, transport, card: () => app.access.cards[0]! };
  }

  it("shows the waiting state after Allow and Allowed only when the service says so", async () => {
    const { app, card } = await ask();
    expect(card().confirming).toBe(false);
    const pending = app.access.resolve(card().request.id, true, []);
    expect(card().confirming).toBe(true);
    expect(card().decision).toBe("pending");
    await pending;
    await until(() => card().decision === "allowed");
    expect(card().confirming).toBe(false);
  });

  it("becomes Denied when the native dialog is cancelled", async () => {
    const { app, transport } = await open("fresh", { confirmDelayMs: 20, confirmChoice: "cancel" });
    void transport;
    const production = app.projectConnections.find((c) => c.environment === "production")!;
    await app.setDefaultConnection(production.id);
    await app.queries.newQueryTab();
    app.threads.composer.text = "signups last week";
    await app.threads.composer.send();
    await until(() => app.access.cards.some((c) => c.decision === "pending"));
    const card = () => app.access.cards[0]!;
    await app.access.resolve(card().request.id, true, []);
    await until(() => card().decision === "denied");
    expect(card().confirming).toBe(false);
  });

  it("denies at once without a waiting state", async () => {
    const { app, card } = await ask();
    await app.access.resolve(card().request.id, false, []);
    expect(card().decision).toBe("denied");
    expect(card().confirming).toBe(false);
  });
});
