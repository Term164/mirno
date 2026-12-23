import { beforeEach, describe, expect, it } from "vitest";
import { prefs } from "./prefs.svelte";

beforeEach(() => localStorage.clear());

describe("the chosen agent program", () => {
  it("forgets the stored program and model when none is chosen", () => {
    prefs.setProvider("claude", "sonnet");
    expect(localStorage.getItem("mirno.provider")).toBe("claude");
    prefs.setProvider(null, null);
    expect(localStorage.getItem("mirno.provider")).toBeNull();
    expect(localStorage.getItem("mirno.model")).toBeNull();
  });

  it("does not keep the old model beside a new program", () => {
    prefs.setProvider("claude", "sonnet");
    prefs.setProvider("codex", null);
    expect(localStorage.getItem("mirno.provider")).toBe("codex");
    expect(localStorage.getItem("mirno.model")).toBeNull();
  });
});
