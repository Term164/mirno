import { afterEach, describe, expect, it } from "vitest";
import { prefs } from "../prefs.svelte";
import { gate, lost, open } from "../testing/harness";
import { until } from "../testing/wait";

describe("a summary for an agent that takes over", () => {
  async function takeOver() {
    const { app, transport } = await open("investigation");
    const thread = app.threads.list.items.find(
      (t) => transport.service.messages.get(t.id)?.length,
    )!;
    await app.threads.conversations.open(thread.id);
    prefs.setProvider("claude-code", null);
    const { summaries } = app.threads.composer;
    await summaries.look(thread.id, "claude-code");
    const send = async (text: string) => {
      const prompts = gate(transport, "sendPrompt");
      app.threads.composer.text = text;
      await app.threads.composer.send();
      await until(
        () =>
          app.threads.conversations.conversation(thread.id).messages.at(-1)?.outcome ===
          "completed",
      );
      return prompts.seen.at(-1);
    };
    const offer = () => summaries.offer(thread.id, "claude-code");
    return { app, transport, thread, summaries, send, offer };
  }

  afterEach(() => prefs.setProvider("codex", null));

  it("sends nothing along that the person has not opened", async () => {
    const { send, offer } = await takeOver();
    expect(offer()?.draft.answeredBy).toEqual(["Codex"]);
    expect(await send("Go on")).toMatchObject({ providerId: "claude-code", summary: null });
  });

  it("sends the text as the person left it, once", async () => {
    const { app, thread, summaries, send, offer } = await takeOver();
    summaries.review(thread.id, "claude-code");
    expect(offer()?.text).toBe(offer()?.draft.text);
    summaries.write(thread.id, "claude-code", "Only this.");
    await summaries.look(thread.id, "claude-code");
    expect(offer()?.text).toBe("Only this.");
    expect(await send("Go on")).toMatchObject({ summary: "Only this." });
    expect(offer()).toBeNull();
    const asked = app.threads.conversations
      .conversation(thread.id)
      .messages.findLast((m) => m.role === "user");
    expect(asked?.parts.map((p) => p.kind)).toEqual(["summary", "text"]);
    await summaries.look(thread.id, "claude-code");
    expect(offer()).toBeNull();
    expect(await send("More")).toMatchObject({ summary: null });
  });

  it("leaves it out again, and keeps it when the message was not sent", async () => {
    const { app, transport, thread, summaries, offer } = await takeOver();
    summaries.review(thread.id, "claude-code");
    const prompts = gate(transport, "sendPrompt");
    prompts.fail(lost);
    app.threads.composer.text = "Go on";
    await app.threads.composer.send();
    expect(offer()?.text).toBe(offer()?.draft.text);
    summaries.leaveOut(thread.id, "claude-code");
    expect(offer()?.text).toBeNull();
  });

  it("is opened again when there is more to tell, but what the person wrote stays", async () => {
    const { transport, thread, summaries, offer } = await takeOver();
    const more = async (id: string) => {
      const messages = transport.service.messages.get(thread.id)!;
      const pair = messages.slice(0, 2).map((m) => ({ ...m, id: `${m.id}-${id}` }));
      transport.service.messages.set(thread.id, [...messages, ...pair]);
      await summaries.look(thread.id, "claude-code");
    };
    summaries.review(thread.id, "claude-code");
    await more("first");
    expect(offer()).toMatchObject({ text: null, isBehind: false });
    summaries.review(thread.id, "claude-code");
    summaries.write(thread.id, "claude-code", "Mine.");
    await more("second");
    expect(offer()).toMatchObject({ text: "Mine.", isBehind: true });
    summaries.review(thread.id, "claude-code");
    expect(offer()).toMatchObject({ text: offer()!.draft.text, isBehind: false });
  });

  it("shows a failed look beside the composer, not in the project pane", async () => {
    const { app, transport } = await takeOver();
    gate(transport, "draftSummary").fail(lost);
    const thread = app.threads.list.items[0]!;
    await app.threads.composer.summaries.look(thread.id, "claude-code");
    expect(app.threads.composer.error?.message).toBe(lost.message);
    expect(app.railError).toBeNull();
  });
});
