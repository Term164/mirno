import { describe, expect, it } from "vitest";
import { open } from "../testing/harness";

describe("tab pinning", () => {
  it("never retargets an open tab when the default connection changes", async () => {
    const { app } = await open("investigation");
    const tab = app.tabs.activeQuery!;
    const before = tab.connectionId;
    expect(app.connection(before)?.environment).toBe("production");
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    await app.setDefaultConnection(local.id);
    expect(app.defaultConnection?.id).toBe(local.id);
    expect(tab.connectionId).toBe(before);
    expect(app.tabs.activeQuery?.connectionId).toBe(before);
  });

  it("starts new tabs on the default connection", async () => {
    const { app } = await open("investigation");
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    await app.setDefaultConnection(local.id);
    const tab = await app.queries.newQueryTab();
    expect(tab?.connectionId).toBe(local.id);
  });

  it("copies to another connection as an unexecuted copy and leaves the original alone", async () => {
    const { app } = await open("investigation");
    const original = app.tabs.activeQuery!;
    const local = app.projectConnections.find((c) => c.environment === "local")!;
    const copy = await app.queries.copyTabTo(original, local.id);
    expect(copy).not.toBeNull();
    expect(copy!.connectionId).toBe(local.id);
    expect(copy!.isCopy).toBe(true);
    expect(copy!.versions).toHaveLength(0);
    expect(copy!.activeResult).toBeNull();
    expect(copy!.sql).toBe(original.sql);
    expect(original.connectionId).not.toBe(local.id);
  });
});
