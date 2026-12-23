import type { ServiceEvent } from "@mirno/contracts";
import { MirnoClient } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { parseParamValue } from "./params";
import { statusBarConnection } from "./status";
import { AppState } from "./state/app.svelte";
import { Conversation } from "./state/conversation.svelte";
import { fixture } from "./testing/fixtures";
import { createMemoryTransport } from "./testing/memory-transport";
import { secretStateText } from "./setup/text";

/** A newer service may send a kind this window does not know. It must not stop the window. */
describe("a kind from a newer service", () => {
  const warn = vi.spyOn(console, "warn");

  beforeEach(() => warn.mockImplementation(() => undefined));
  afterEach(() => warn.mockReset());

  it("is skipped when it arrives as an event", async () => {
    const app = new AppState(
      new MirnoClient(createMemoryTransport(fixture("fresh").seed, { agentDelayMs: 0 })),
    );
    await app.start();
    expect(() => app.handle({ kind: "future" } as unknown as ServiceEvent)).not.toThrow();
    expect(() =>
      app.threads.conversations.handleAgent({ kind: "future", threadId: "t" } as never),
    ).not.toThrow();
    expect(() =>
      new Conversation("t", () => null).apply({ kind: "future" } as never),
    ).not.toThrow();
    expect(warn).toHaveBeenCalledTimes(3);
    app.dispose();
  });

  it("gets a plain reading where text is needed", () => {
    expect(statusBarConnection("connected", "future" as never).warn).toBe(true);
    expect(secretStateText("password", "future" as never)).toContain("cannot tell");
    expect(parseParamValue("future" as never, "x").ok).toBe(false);
  });
});
