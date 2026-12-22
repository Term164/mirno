import { describe, expect, it, vi } from "vitest";
import { closeThisWindow, watchWindowClose } from "./window-close";

function leave(type: "beforeunload" | "pagehide"): Event {
  const event = new Event(type, { cancelable: true });
  window.dispatchEvent(event);
  return event;
}

describe("in a browser", () => {
  it("gives the page one last chance to save, once, on beforeunload and pagehide", () => {
    const beforeClose = vi.fn(async () => true);
    const stop = watchWindowClose({ beforeClose });
    expect(leave("beforeunload").defaultPrevented).toBe(false);
    leave("pagehide");
    expect(beforeClose).toHaveBeenCalledTimes(1);
    stop();
  });

  it("asks the browser to prompt only while there is unsaved input", () => {
    let unsaved = true;
    const beforeClose = vi.fn(async () => true);
    const stop = watchWindowClose({ beforeClose, unsaved: () => unsaved });
    expect(leave("beforeunload").defaultPrevented).toBe(true);
    unsaved = false;
    expect(leave("beforeunload").defaultPrevented).toBe(false);
    leave("pagehide");
    expect(beforeClose).not.toHaveBeenCalled();
    stop();
  });

  it("stops listening when told to", () => {
    const beforeClose = vi.fn(async () => true);
    watchWindowClose({ beforeClose })();
    leave("beforeunload");
    expect(beforeClose).not.toHaveBeenCalled();
  });

  it("closes with window.close()", async () => {
    const close = vi.spyOn(window, "close").mockImplementation(() => undefined);
    await closeThisWindow();
    expect(close).toHaveBeenCalledTimes(1);
  });
});
