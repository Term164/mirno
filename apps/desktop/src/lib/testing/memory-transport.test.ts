import type { Request } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { analyze, createMemoryTransport } from "./memory-transport";
import { fixture } from "./fixtures";
import {
  fallbackScenario,
  fillText,
  scenarioFor,
  scenarios,
  signupsScenario,
} from "./memory/scenario";

describe("scenarios", () => {
  it("pick the scenario whose trigger matches, else the fallback", () => {
    expect(scenarioFor("Which country gained the most signups?")).toBe(signupsScenario);
    expect(scenarioFor("Tell me a joke")).toBe(fallbackScenario);
    expect(scenarios.every((s) => s.steps.length > 0)).toBe(true);
  });

  it("fill placeholders and leave unknown ones empty", () => {
    expect(fillText("{a} and {b}.", { a: "one" })).toBe("one and .");
  });

  it("can be replaced per transport", async () => {
    const custom = {
      id: "custom",
      trigger: /hello/,
      steps: [{ kind: "say" as const, text: "Hi." }],
    };
    const transport = createMemoryTransport(fixture("fresh").seed, { agentDelayMs: 0 }, [custom]);
    expect(scenarioFor("hello", [custom])).toBe(custom);
    expect(transport.service.log).toHaveLength(0);
  });
});

describe("the in-memory service", () => {
  it("answers a request kind it does not know with an error, not an exception", async () => {
    const transport = createMemoryTransport(fixture("fresh").seed);
    const unknown = { kind: "fromANewerService" } as unknown as Request;
    const outcome = await transport.send(unknown);
    expect(outcome.kind).toBe("error");
    const inherited = await transport.send({ kind: "toString" } as unknown as Request);
    expect(inherited.kind).toBe("error");
  });

  it("splits statements and counts parameters", () => {
    const spans = analyze("SELECT ?, ?; DELETE FROM t");
    expect(spans.map((s) => s.classification.kind)).toEqual(["read", "write"]);
    expect(spans[0]?.classification).toEqual({ kind: "read", parameters: 2 });
  });
});
