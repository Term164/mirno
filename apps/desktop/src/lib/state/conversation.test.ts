import type { AccessRequest, AgentEvent, Message } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { Conversation } from "./conversation.svelte";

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

describe("conversation refreshed after the link came back", () => {
  const stored = (text: string): Message => ({
    id: "m1",
    threadId: "th1",
    role: "agent",
    author: "Codex",
    target,
    parts: [{ kind: "text", text }],
    createdAt: "2026-12-22T10:00:00Z",
  });

  it("takes the stored text but keeps the turn flags of a message this window was streaming", () => {
    const c = new Conversation("th1");
    c.apply({ kind: "turnStarted", ...base, providerId: "codex" }, name);
    c.apply({ kind: "textDelta", ...base, text: "Slov" }, name);
    c.refresh([stored("Slovenia gained 19.")]);
    expect(c.messages[0]).toMatchObject({
      parts: [{ kind: "text", text: "Slovenia gained 19." }],
      streaming: true,
      turnId: "t1",
    });
    expect(c.running).toBe(true);
  });

  it("does not decide that a turn ended, even when the stored message looks complete", () => {
    const c = new Conversation("th1");
    c.apply({ kind: "turnStarted", ...base, providerId: "codex" }, name);
    c.refresh([stored("Done.")]);
    expect(c.messages[0]!.streaming).toBe(true);
    expect(c.activeTurn).not.toBeNull();
  });

  it("adds messages the window missed and keeps a streaming one the service does not know yet", () => {
    const c = new Conversation("th1");
    c.apply({ kind: "turnStarted", ...base, messageId: "m2", providerId: "codex" }, name);
    c.refresh([stored("Earlier answer.")]);
    expect(c.messages.map((m) => m.id)).toEqual(["m1", "m2"]);
    expect(c.messages[0]!.streaming).toBe(false);
    expect(c.messages[1]!.streaming).toBe(true);
  });
});
