import { describe, expect, it } from "vitest";
import { nextClose } from "./close-lifecycle";

describe("closing a tab", () => {
  it("saves first, then closes", () => {
    expect(nextClose("open", "request")).toEqual({ state: "saving", action: "save" });
    expect(nextClose("saving", "saved")).toEqual({ state: "open", action: "close" });
  });

  it("ignores a second request while the save is on its way", () => {
    expect(nextClose("saving", "request")).toEqual({ state: "saving", action: "ignore" });
  });

  it("keeps the tab when the save fails and closes it when asked again", () => {
    expect(nextClose("saving", "failed")).toEqual({ state: "refused", action: "none" });
    expect(nextClose("refused", "request")).toEqual({ state: "refused", action: "close" });
  });

  it("refuses from the open state too, which is how closing the window reports a failure", () => {
    expect(nextClose("open", "failed")).toEqual({ state: "refused", action: "none" });
    expect(nextClose("refused", "failed")).toEqual({ state: "refused", action: "none" });
  });

  it("asks for a save again after the person types on", () => {
    expect(nextClose("refused", "edited")).toEqual({ state: "open", action: "none" });
    expect(nextClose("saving", "edited")).toEqual({ state: "saving", action: "none" });
    expect(nextClose("open", "edited")).toEqual({ state: "open", action: "none" });
  });

  it("does not close on a stray saved event", () => {
    expect(nextClose("open", "saved")).toEqual({ state: "open", action: "none" });
    expect(nextClose("refused", "saved")).toEqual({ state: "refused", action: "none" });
  });
});
