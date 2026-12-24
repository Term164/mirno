import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const host = vi.hoisted(() => ({
  inside: true,
  calls: [] as { command: string; args: Record<string, unknown> }[],
  channel: null as { onmessage: (message: unknown) => void } | null,
}));

vi.mock("./transport/shared", () => ({ insideTauri: () => host.inside }));
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class {
    onmessage: (message: unknown) => void = () => undefined;
    constructor() {
      host.channel = this;
    }
  },
  invoke: async (command: string, args: Record<string, unknown>) => {
    host.calls.push({ command, args });
  },
}));

import { settle } from "./testing/wait";
import { defaults } from "@mirno/contracts";
import { closeThisWindow, closeThisWindowOrSay, watchWindowClose } from "./window-close";

const answers = () =>
  host.calls.filter((call) => call.command === "answer_close").map((call) => call.args["decision"]);

beforeEach(() => {
  host.inside = true;
  host.calls = [];
  host.channel = null;
});
afterEach(() => vi.restoreAllMocks());

describe("in the desktop app", () => {
  it("opens one channel for its own window and answers close when the page agrees", async () => {
    watchWindowClose({ beforeClose: async () => true });
    await settle();
    expect(host.calls.map((call) => call.command)).toEqual(["watch_close"]);
    host.channel?.onmessage({});
    await settle();
    expect(answers()).toEqual(["close"]);
  });

  it("answers stay when the page keeps the window open", async () => {
    watchWindowClose({ beforeClose: async () => false });
    await settle();
    host.channel?.onmessage({});
    await settle();
    expect(answers()).toEqual(["stay"]);
  });

  it("gives no answer when the page throws, so the host's limit decides", async () => {
    watchWindowClose({
      beforeClose: async () => {
        throw new Error("broken");
      },
    });
    await settle();
    host.channel?.onmessage({});
    await settle();
    expect(answers()).toEqual([]);
  });

  it("stops answering after it was stopped", async () => {
    const stop = watchWindowClose({ beforeClose: async () => true });
    await settle();
    stop();
    host.channel?.onmessage({});
    await settle();
    expect(answers()).toEqual([]);
  });

  it("closes the window on request without a question", async () => {
    await closeThisWindow();
    expect(answers()).toEqual(["close"]);
  });

  it("says so when the window is still there after it was asked to close", async () => {
    vi.useFakeTimers();
    try {
      const stayed = vi.fn();
      vi.stubGlobal("document", { visibilityState: "visible" });
      closeThisWindowOrSay(stayed);
      await vi.advanceTimersByTimeAsync(defaults.setupWindow.closeHintDelayMs);
      expect(answers()).toEqual(["close"]);
      expect(stayed).toHaveBeenCalledTimes(1);

      stayed.mockClear();
      vi.stubGlobal("document", { visibilityState: "hidden" });
      closeThisWindowOrSay(stayed);
      await vi.advanceTimersByTimeAsync(defaults.setupWindow.closeHintDelayMs);
      expect(stayed).not.toHaveBeenCalled();
    } finally {
      vi.unstubAllGlobals();
      vi.useRealTimers();
    }
  });
});
