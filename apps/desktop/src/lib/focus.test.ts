import { describe, expect, it, vi } from "vitest";
import { FocusSignal } from "./focus.svelte";

describe("FocusSignal", () => {
  it("does nothing until somebody asks", () => {
    const focus = vi.fn();
    new FocusSignal().consume(focus);
    expect(focus).not.toHaveBeenCalled();
  });

  it("answers each request once, and several at a time as one", () => {
    const signal = new FocusSignal();
    const focus = vi.fn();
    signal.request();
    signal.request();
    signal.consume(focus);
    signal.consume(focus);
    expect(focus).toHaveBeenCalledTimes(1);
    signal.request();
    signal.consume(focus);
    expect(focus).toHaveBeenCalledTimes(2);
  });

  it("keeps a request for the view that appears next, but not for the one after it", () => {
    const signal = new FocusSignal();
    const [first, second] = [vi.fn(), vi.fn()];
    signal.request();
    signal.consume(first);
    signal.consume(second);
    expect(first).toHaveBeenCalledTimes(1);
    expect(second).not.toHaveBeenCalled();
  });
});
