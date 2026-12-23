import type { Context } from "./steps";
import { COVERAGE, STEPS } from "./steps";
import { describe, expect, it } from "vitest";

/** A context that names every id it is asked for, so a step can say which request it sends. */
const anyIds: Context = {
  side: "memory",
  ids: new Proxy({}, { get: () => "x" }) as Record<string, string>,
};

describe("the parity steps cover the requests", () => {
  const sent = new Set(STEPS.map((step) => step.request(anyIds).kind));

  it("has a step for every kind that says it has one", () => {
    const missing = Object.entries(COVERAGE)
      .filter(([kind, how]) => how === "step" && !sent.has(kind as never))
      .map(([kind]) => kind);
    expect(missing).toEqual([]);
  });

  it("does not leave a step for a kind that is listed as exempt", () => {
    const covered = Object.entries(COVERAGE)
      .filter(([kind, how]) => how !== "step" && sent.has(kind as never))
      .map(([kind]) => kind);
    expect(covered).toEqual([]);
  });

  it("gives every exemption a reason", () => {
    for (const how of Object.values(COVERAGE)) {
      if (how !== "step") expect(how.exempt.trim().length).toBeGreaterThan(10);
    }
  });
});
