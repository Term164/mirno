import { describe, expect, it } from "vitest";
import { Latest, LatestByKey } from "./latest";

describe("Latest", () => {
  it("counts only the newest request", () => {
    const latest = new Latest();
    const first = latest.begin();
    const second = latest.begin();
    expect(first()).toBe(false);
    expect(second()).toBe(true);
  });

  it("ends every request on invalidate", () => {
    const latest = new Latest();
    const ticket = latest.begin();
    latest.invalidate();
    expect(ticket()).toBe(false);
    expect(latest.begin()()).toBe(true);
  });
});

describe("LatestByKey", () => {
  it("keeps keys apart", () => {
    const latest = new LatestByKey<string>();
    const a = latest.begin("a");
    const b = latest.begin("b");
    latest.begin("a");
    expect(a()).toBe(false);
    expect(b()).toBe(true);
  });

  it("turns tickets stale when a key is dropped", () => {
    const latest = new LatestByKey<string>();
    const ticket = latest.begin("a");
    latest.drop("a");
    expect(ticket()).toBe(false);
  });
});
