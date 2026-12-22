import { describe, expect, it, vi } from "vitest";
import { FocusSignal } from "./focus.svelte";

describe("FocusSignal", () => {
  it("does nothing until someone asks", () => {
    const listener = new FocusSignal().listener();
    const focus = vi.fn();
    listener.consume(focus);
    expect(focus).not.toHaveBeenCalled();
  });

  it("focuses once for any number of requests made since the last look", () => {
    const signal = new FocusSignal();
    const listener = signal.listener();
    const focus = vi.fn();
    signal.request();
    signal.request();
    listener.consume(focus);
    listener.consume(focus);
    expect(focus).toHaveBeenCalledTimes(1);
    signal.request();
    listener.consume(focus);
    expect(focus).toHaveBeenCalledTimes(2);
  });

  it("answers a request made before the view existed", () => {
    const signal = new FocusSignal();
    signal.request();
    const focus = vi.fn();
    signal.listener().consume(focus);
    expect(focus).toHaveBeenCalledTimes(1);
  });

  it("keeps a separate position for each listener", () => {
    const signal = new FocusSignal();
    const first = signal.listener();
    const second = signal.listener();
    const focus = vi.fn();
    signal.request();
    first.consume(focus);
    second.consume(focus);
    expect(focus).toHaveBeenCalledTimes(2);
  });
});
