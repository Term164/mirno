import { MirnoClient } from "@mirno/contracts";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fixture, type FixtureName } from "../testing/fixtures";
import { gate, open } from "../testing/harness";
import { createMemoryTransport } from "../testing/memory-transport";
import { AppState } from "./app.svelte";

const apps: AppState[] = [];

async function started(name: FixtureName, confirmChoice: "allow" | "cancel" = "allow") {
  const transport = createMemoryTransport(fixture(name).seed, { confirmDelayMs: 0, confirmChoice });
  const app = new AppState(new MirnoClient(transport));
  apps.push(app);
  await app.start();
  return { app, service: transport.service };
}

afterEach(() => {
  for (const app of apps.splice(0)) app.dispose();
});

describe("paired programs", () => {
  it("shows the questions that were open before the window was", async () => {
    const { app } = await started("program-request");
    expect(app.access.ofPrograms.map((c) => c.request.id)).toEqual(["acc_program"]);
    await app.access.resolve("acc_program", true, []);
    expect(app.access.ofPrograms).toEqual([]);
    expect(app.access.grants.some((g) => g.actor.kind === "externalClient")).toBe(true);
  });

  it("ends a question that was settled while the link was down", async () => {
    const { app, service } = await started("program-request");
    service.listeners.clear();
    await service.access.resolve("acc_program", false, []);
    await app.refetchAfterReconnect();
    expect(app.access.get("acc_program")?.decision).toBe("expired");
  });

  it("removes a program with its access and questions", async () => {
    const { app } = await started("program-request");
    await app.programs.load();
    expect(app.programs.list).toHaveLength(1);
    expect(await app.programs.remove("cli_seed")).toBe(true);
    expect(app.programs.list).toEqual([]);
    expect(app.access.ofPrograms).toEqual([]);
  });

  it("pairs only after a yes, and lists the program once", async () => {
    const { app } = await started("fresh");
    const client = await app.programs.pair(app.projectId!, "Editor");
    expect(app.programs.list).toEqual([client]);
    const refused = await started("fresh", "cancel");
    expect(await refused.app.programs.pair(refused.app.projectId!, "Editor")).toBeNull();
    expect(refused.app.programs.error?.code).toBe("PERMISSION_DENIED");
    expect(refused.app.programs.pairing).toBe(false);
  });

  it("does not ask for programs before they were shown", async () => {
    const { app, service } = await started("program-request");
    await app.refetchAfterReconnect();
    expect(service.log.some((r) => r.kind === "listClients")).toBe(false);
  });

  it("leaves out a program that was removed while the list was being fetched", async () => {
    const { app, transport } = await open("program-request");
    await app.programs.load();
    const [program] = app.programs.list;
    expect(program).toBeDefined();
    const lists = gate(transport, "listClients");
    lists.close();
    const loading = app.programs.load();
    await vi.waitUntil(() => lists.seen.length === 1);
    app.handle({ kind: "clientRemoved", clientId: program!.id });
    await lists.release();
    await loading;
    expect(app.programs.list).toEqual([]);
  });
});
