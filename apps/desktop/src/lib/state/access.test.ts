import type { AccessRequest } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { AccessState } from "./access.svelte";
import { Workspace } from "./workspace.svelte";

const target = { projectId: "p", connectionId: "c", revision: 1, database: "d" };
const request: AccessRequest = {
  id: "ar1",
  actor: { kind: "agent", providerId: "codex", threadId: "th1" },
  target,
  actions: ["readMetadata", "runQuery"],
  tables: [{ schema: "core", name: "accounts" }],
  reason: "Compare signups",
  providerName: "Codex",
  leavesDevice: true,
};

const workspace = new Workspace("p");
const newCards = () =>
  new AccessState({
    client: undefined as never,
    workspace,
    shown: () => workspace,
    report: () => undefined,
    connection: () => null,
    providers: { find: () => null } as never,
  });

describe("access cards", () => {
  it("starts pending, waits for confirmation, and only an AccessResolved allows", () => {
    const cards = newCards();
    cards.requested(request, "th1");
    expect(cards.get("ar1")).toMatchObject({ decision: "pending", confirming: false });
    cards.setConfirming("ar1", true);
    expect(cards.get("ar1")).toMatchObject({ decision: "pending", confirming: true });
    cards.resolved("ar1", "allowed");
    expect(cards.get("ar1")).toMatchObject({ decision: "allowed", confirming: false });
  });

  it("turns to denied when the native dialog is cancelled", () => {
    const cards = newCards();
    cards.requested(request, "th1");
    cards.setConfirming("ar1", true);
    cards.resolved("ar1", "denied");
    expect(cards.get("ar1")).toMatchObject({ decision: "denied", confirming: false });
  });

  it("applies a decision that arrives before the request", () => {
    const cards = newCards();
    cards.resolved("ar1", "allowed");
    cards.requested(request, "th1");
    expect(cards.get("ar1")?.decision).toBe("allowed");
  });

  it("shows a failure on the card and ends the waiting state", () => {
    const cards = newCards();
    cards.requested(request, "th1");
    cards.setConfirming("ar1", true);
    cards.fail("ar1", { code: "INTERNAL", message: "no dialog" });
    expect(cards.get("ar1")).toMatchObject({
      decision: "pending",
      confirming: false,
      error: { message: "no dialog" },
    });
  });

  it("ignores a duplicate request", () => {
    const cards = newCards();
    cards.requested(request, "th1");
    cards.resolved("ar1", "denied");
    cards.requested(request, "th1");
    expect(cards.cards).toHaveLength(1);
    expect(cards.get("ar1")?.decision).toBe("denied");
  });
});

describe("access when a connection goes away", () => {
  it("tells the person that a pending request has nothing left to allow", () => {
    const cards = newCards();
    cards.requested(request, "th1");
    cards.connectionRemoved("c", "Production");
    expect(cards.get("ar1")?.error?.message).toBe(
      "Production was removed, so there is nothing to allow.",
    );
    expect(cards.get("ar1")?.decision).toBe("pending");
  });

  it("leaves decided requests and other connections alone", () => {
    const cards = newCards();
    cards.requested(request, "th1", "allowed");
    cards.requested({ ...request, id: "ar2", target: { ...target, connectionId: "other" } }, "th1");
    cards.connectionRemoved("c", "Production");
    expect(cards.get("ar1")?.error).toBeNull();
    expect(cards.get("ar2")?.error).toBeNull();
  });
});
