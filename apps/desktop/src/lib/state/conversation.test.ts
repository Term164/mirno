import type { AccessRequest, ActiveTurn, AgentEvent, Message, Thread } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { Conversation } from "./conversation.svelte";

const base = { turnId: "t1", threadId: "th1", messageId: "m1" };
const name = () => "Codex";
const target = { projectId: "p", connectionId: "c", revision: 1, database: "d" };
const question: Message = {
  id: "q1",
  threadId: "th1",
  role: "user",
  providerId: null,
  author: null,
  target,
  parts: [{ kind: "text", text: "Which country?" }],
  createdAt: "2026-12-22T09:59:00Z",
};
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
    const c = new Conversation("th1", name);
    const events: AgentEvent[] = [
      { kind: "turnStarted", ...base, providerId: "codex", question },
      { kind: "textDelta", ...base, change: 1, text: "Slovenia " },
      {
        kind: "tool",
        ...base,
        change: 2,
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
        change: 3,
        activity: {
          callId: "k1",
          tool: "run_read_query",
          summary: "Ran 1 query",
          detail: null,
          state: "succeeded",
        },
      },
      { kind: "textDelta", ...base, change: 4, text: "gained 19." },
      { kind: "turnFinished", ...base, outcome: "completed", error: null },
    ];
    for (const event of events) c.apply(event);
    expect(c.messages.map((m) => m.id)).toEqual(["q1", "m1"]);
    const message = c.messages[1]!;
    expect(message.parts.map((p) => p.kind)).toEqual(["text", "tool", "text"]);
    expect(message.parts[0]).toEqual({ kind: "text", text: "Slovenia " });
    expect(message.parts[1]).toMatchObject({ kind: "tool", activity: { state: "succeeded" } });
    expect(message.author).toBe("Codex");
    expect(message.streaming).toBe(false);
    expect(c.activeTurn).toBeNull();
  });

  it("shows a question above its answer, whichever of the reply and the events comes first", () => {
    const reply = (c: Conversation) => c.addUserMessage(question);
    const events = (c: Conversation) => {
      c.apply({ kind: "turnStarted", ...base, providerId: "codex", question });
      c.apply({ kind: "textDelta", ...base, change: 1, text: "Slovenia" });
    };
    for (const order of [
      [reply, events],
      [events, reply],
    ]) {
      const c = new Conversation("th1", name);
      for (const step of order) step(c);
      expect(c.messages.map((m) => m.id)).toEqual(["q1", "m1"]);
    }
  });

  it("creates the message when a delta arrives before turnStarted", () => {
    const c = new Conversation("th1", name);
    c.apply({ kind: "textDelta", ...base, change: 1, text: "Hi" });
    c.apply({ kind: "turnStarted", ...base, providerId: "codex", question });
    expect(c.messages.map((m) => m.id)).toEqual(["q1", "m1"]);
    expect(c.messages[1]!.parts).toEqual([{ kind: "text", text: "Hi" }]);
    expect(c.running).toBe(true);
  });

  it("records a failed turn with its error", () => {
    const c = new Conversation("th1", name);
    c.apply({ kind: "turnStarted", ...base, providerId: "codex", question });
    c.apply({
      kind: "turnFinished",
      ...base,
      outcome: "failed",
      error: { code: "PROVIDER_UNAVAILABLE", message: "gone" },
    });
    expect(c.messages[1]!.error?.message).toBe("gone");
    expect(c.messages[1]!.outcome).toBe("failed");
  });
});

describe("a conversation loaded from the service", () => {
  const message = (id: string, text: string, role: Message["role"] = "agent"): Message => ({
    id,
    threadId: "th1",
    role,
    providerId: role === "agent" ? "codex" : null,
    author: role === "agent" ? "Codex" : null,
    target,
    parts: text === "" ? [] : [{ kind: "text", text }],
    createdAt: "2026-12-22T10:00:00Z",
  });
  const thread = (messages: Message[], activeTurn: ActiveTurn | null = null): Thread => ({
    summary: { id: "th1", projectId: "p", title: "T", pinned: false, updatedAt: "" },
    messages,
    artifactIds: [],
    activeTurn,
  });
  const active = (change: number): ActiveTurn => ({ turnId: "t1", messageId: "m1", change });
  const started: AgentEvent = { kind: "turnStarted", ...base, providerId: "codex", question };
  const delta = (change: number, text: string): AgentEvent => ({
    kind: "textDelta",
    ...base,
    change,
    text,
  });
  const finished: AgentEvent = {
    kind: "turnFinished",
    ...base,
    outcome: "completed",
    error: null,
  };
  const textOf = (c: Conversation, id = "m1"): string =>
    c.messages
      .find((m) => m.id === id)!
      .parts.map((p) => (p.kind === "text" ? p.text : ""))
      .join("");

  it("holds the whole answer once, whenever it is read and whenever it arrives", async () => {
    const words = ["one ", "two ", "three ", "four"];
    const events = [started, ...words.map((word, at) => delta(at + 1, word)), finished];
    // The window asks after `asked` events, the service reads the thread after `read` of them, and
    // the answer arrives after `shown`.
    for (let asked = 0; asked <= events.length; asked += 1)
      for (let read = asked; read <= events.length; read += 1)
        for (let shown = asked; shown <= events.length; shown += 1) {
          const c = new Conversation("th1", name);
          const done = read === events.length;
          const changes = Math.min(Math.max(read - 1, 0), words.length);
          const text = words.slice(0, changes).join("");
          const answer =
            read === 0 ? thread([]) : thread([message("m1", text)], done ? null : active(changes));
          for (const event of events.slice(0, asked)) c.apply(event);
          let arrive = (_: Thread): void => undefined;
          const loading = c.load(() => new Promise((resolve) => (arrive = resolve)));
          for (const event of events.slice(asked, shown)) c.apply(event);
          arrive(answer);
          await loading;
          for (const event of events.slice(shown)) c.apply(event);
          const at = `asked ${asked}, read ${read}, shown ${shown}`;
          expect(textOf(c), at).toBe(words.join(""));
          expect(c.running, at).toBe(false);
          expect(c.messages[0]!.streaming, at).toBe(false);
        }
  });

  it("shows that an answer is being written after the window was reloaded", async () => {
    const c = new Conversation("th1", name);
    await c.load(() => Promise.resolve(thread([message("m1", "So far")], active(3))));
    expect(c.running).toBe(true);
    expect(c.messages[0]).toMatchObject({ streaming: true, turnId: "t1", author: "Codex" });
  });

  it("notices a turn that ended while the link was down", async () => {
    const c = new Conversation("th1", name);
    c.apply(started);
    c.apply(delta(1, "Slov"));
    c.stopping = true;
    await c.load(() => Promise.resolve(thread([message("m1", "Slovenia gained 19.")])));
    expect(c.running).toBe(false);
    expect(c.stopping).toBe(false);
    expect(c.messages[0]!.streaming).toBe(false);
    expect(textOf(c)).toBe("Slovenia gained 19.");
  });

  it("keeps a question that was sent while the thread was on its way", async () => {
    const c = new Conversation("th1", name);
    await c.load(() => {
      c.addUserMessage(message("u2", "And Austria?", "user"));
      return Promise.resolve(thread([message("m1", "Earlier.")]));
    });
    expect(c.messages.map((m) => m.id)).toEqual(["m1", "u2"]);
  });

  it("drops a message the service no longer has, and still knows which answer was stopped", async () => {
    const c = new Conversation("th1", name);
    c.addUserMessage(message("gone", "Old", "user"));
    c.apply(started);
    c.apply({ ...finished, outcome: "stopped" } as AgentEvent);
    await c.load(() => Promise.resolve(thread([message("m1", "Half")])));
    expect(c.messages.map((m) => [m.id, m.outcome])).toEqual([["m1", "stopped"]]);
  });

  it("knows that an answer was stopped when the thread was read just before it heard so", async () => {
    const c = new Conversation("th1", name);
    await c.load(() => Promise.resolve(thread([question, message("m1", "Half")])));
    c.apply({ ...finished, outcome: "stopped" } as AgentEvent);
    expect(c.messages.at(-1)).toMatchObject({ outcome: "stopped", streaming: false });
    expect(textOf(c)).toBe("Half");
  });

  it("stays as it was when the thread cannot be fetched", async () => {
    const c = new Conversation("th1", name);
    c.apply(started);
    await expect(c.load(() => Promise.reject(new Error("gone")))).rejects.toThrow("gone");
    c.apply(delta(1, "Hi"));
    expect(c.loaded).toBe(false);
    expect(textOf(c)).toBe("Hi");
  });
});
