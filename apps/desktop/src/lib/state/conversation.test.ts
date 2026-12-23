import type { AccessRequest, AgentEvent, Message } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { AccessCards, Conversation } from "./conversation.svelte";

const base = { turnId: "t1", threadId: "th1", messageId: "m1" };
const name = () => "Codex";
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

describe("conversation", () => {
  it("builds one message from streamed events in arrival order", () => {
    const c = new Conversation("th1");
    const events: AgentEvent[] = [
      { kind: "turnStarted", ...base, providerId: "codex" },
      { kind: "textDelta", ...base, text: "Slovenia " },
      {
        kind: "tool",
        ...base,
        activity: {
          callId: "k1",
          tool: "run_read_query",
          summary: "Ran 1 query",
          detail: null,
          state: "running",
        },
      },
      {
        kind: "tool",
        ...base,
        activity: {
          callId: "k1",
          tool: "run_read_query",
          summary: "Ran 1 query",
          detail: null,
          state: "succeeded",
        },
      },
      { kind: "textDelta", ...base, text: "gained 19." },
      { kind: "turnFinished", ...base, outcome: "completed", error: null },
    ];
    for (const event of events) c.apply(event, name);
    expect(c.messages).toHaveLength(1);
    const message = c.messages[0]!;
    expect(message.parts.map((p) => p.kind)).toEqual(["text", "tool", "text"]);
    expect(message.parts[0]).toEqual({ kind: "text", text: "Slovenia " });
    expect(message.parts[1]).toMatchObject({ kind: "tool", activity: { state: "succeeded" } });
    expect(message.author).toBe("Codex");
    expect(message.streaming).toBe(false);
    expect(c.activeTurn).toBeNull();
  });

  it("creates the message when a delta arrives before turnStarted", () => {
    const c = new Conversation("th1");
    c.apply({ kind: "textDelta", ...base, text: "Hi" }, name);
    c.apply({ kind: "turnStarted", ...base, providerId: "codex" }, name);
    expect(c.messages).toHaveLength(1);
    expect(c.messages[0]!.parts).toEqual([{ kind: "text", text: "Hi" }]);
    expect(c.running).toBe(true);
  });

  it("keeps a message that is still streaming when the stored thread is loaded", () => {
    const c = new Conversation("th1");
    c.apply({ kind: "turnStarted", ...base, providerId: "codex" }, name);
    c.apply({ kind: "textDelta", ...base, text: "partial" }, name);
    const stored: Message = {
      id: "u1",
      threadId: "th1",
      role: "user",
      author: null,
      target,
      parts: [{ kind: "text", text: "Q" }],
      createdAt: "2026-12-22T10:00:00Z",
    };
    c.load([stored]);
    expect(c.messages.map((m) => m.id).sort()).toEqual(["m1", "u1"]);
    expect(c.messages.find((m) => m.id === "m1")!.streaming).toBe(true);
  });

  it("records a failed turn with its error", () => {
    const c = new Conversation("th1");
    c.apply({ kind: "turnStarted", ...base, providerId: "codex" }, name);
    c.apply(
      {
        kind: "turnFinished",
        ...base,
        outcome: "failed",
        error: { code: "PROVIDER_UNAVAILABLE", message: "gone" },
      },
      name,
    );
    expect(c.messages[0]!.error?.message).toBe("gone");
    expect(c.messages[0]!.outcome).toBe("failed");
  });
});

describe("access cards", () => {
  it("starts pending, waits for confirmation, and only an AccessResolved allows", () => {
    const cards = new AccessCards();
    cards.requested(request, "th1");
    expect(cards.get("ar1")).toMatchObject({ decision: "pending", confirming: false });
    cards.setConfirming("ar1", true);
    expect(cards.get("ar1")).toMatchObject({ decision: "pending", confirming: true });
    cards.resolved("ar1", "allowed");
    expect(cards.get("ar1")).toMatchObject({ decision: "allowed", confirming: false });
  });

  it("turns to denied when the native dialog is cancelled", () => {
    const cards = new AccessCards();
    cards.requested(request, "th1");
    cards.setConfirming("ar1", true);
    cards.resolved("ar1", "denied");
    expect(cards.get("ar1")).toMatchObject({ decision: "denied", confirming: false });
  });

  it("applies a decision that arrives before the request", () => {
    const cards = new AccessCards();
    cards.resolved("ar1", "allowed");
    cards.requested(request, "th1");
    expect(cards.get("ar1")?.decision).toBe("allowed");
  });

  it("shows a failure on the card and ends the waiting state", () => {
    const cards = new AccessCards();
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
    const cards = new AccessCards();
    cards.requested(request, "th1");
    cards.resolved("ar1", "denied");
    cards.requested(request, "th1");
    expect(cards.cards).toHaveLength(1);
    expect(cards.get("ar1")?.decision).toBe("denied");
  });
});
