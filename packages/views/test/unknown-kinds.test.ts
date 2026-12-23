import type { Cell, Environment } from "@mirno/contracts";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { copyText, displayCell } from "../src/format/cell";
import { environmentLabel, environmentTone } from "../src/format/target";

/** A newer service may send a kind this window does not know. It must not stop the window. */
describe("a kind from a newer service", () => {
  const warn = vi.spyOn(console, "warn");

  beforeEach(() => warn.mockImplementation(() => undefined));
  afterEach(() => warn.mockReset());

  it("is shown as an unknown value and reported once, without its content", () => {
    const future = { t: "interval", v: "secret row value" } as unknown as Cell;
    expect(displayCell(future).kind).toBe("unsupported");
    expect(copyText(future).incomplete).toBe(true);
    expect(warn).toHaveBeenCalledTimes(2);
    for (const [message] of warn.mock.calls) expect(String(message)).not.toContain("secret");
  });

  it("gets the most careful reading for an environment", () => {
    const future = "staging" as unknown as Environment;
    expect(environmentTone(future)).toBe("production");
    expect(environmentLabel(future)).toBe("Unknown");
    expect(warn).toHaveBeenCalled();
  });
});
