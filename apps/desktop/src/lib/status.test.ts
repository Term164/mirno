import { describe, expect, it } from "vitest";
import { statusBarConnection } from "./status";

describe("status bar connection", () => {
  it("never says Connected while the service is unreachable", () => {
    for (const kind of ["connected", "indexing", "disconnected", null] as const) {
      const shown = statusBarConnection("disconnected", kind);
      expect(shown.text).toMatch(/not reachable/i);
      expect(shown.text).not.toMatch(/^Connected/);
      expect(shown.warn).toBe(true);
    }
  });

  it("says one thing at a time while reconnecting", () => {
    expect(statusBarConnection("connecting", "connected").text).toBe("Reaching the service");
  });

  it("reports the database state when the service is reachable", () => {
    expect(statusBarConnection("connected", "connected")).toEqual({
      text: "Connected",
      warn: false,
    });
    expect(statusBarConnection("connected", "failed").warn).toBe(true);
    expect(statusBarConnection("connected", null).text).toBe("No connection");
  });
});
