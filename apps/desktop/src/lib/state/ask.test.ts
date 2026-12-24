import { describe, expect, it } from "vitest";
import { Ask } from "./ask.svelte";
import type { UiPart } from "./conversation.svelte";

const text: UiPart = { kind: "text", text: "The answer." };
const result = (artifactId: string): UiPart => ({
  kind: "artifact",
  artifactId,
  version: 1,
  title: artifactId,
});
const draft: UiPart = { kind: "proposal", proposalId: "prop_1", title: "A change" };

describe("what of an answer stands beside the question", () => {
  it("is the last result, after what was looked up on the way", () => {
    const parts = [result("first"), text, result("last"), text];
    expect(new Ask("result").made(parts)).toEqual([result("last")]);
  });

  it("is the drafted change, and no result", () => {
    expect(new Ask("result").made([result("rows"), draft, text])).toEqual([draft]);
  });

  it("is only words where an explanation was asked for", () => {
    expect(new Ask("words").made([result("rows"), text])).toEqual([]);
    expect(new Ask("words").made([result("rows"), draft])).toEqual([draft]);
  });

  it("is nothing before anything was made", () => {
    expect(new Ask("result").made([text])).toEqual([]);
  });
});
