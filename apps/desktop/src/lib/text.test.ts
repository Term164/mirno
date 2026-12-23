import { describe, expect, it } from "vitest";
import { humanizeTimestamps, sentenceCase } from "./text";

describe("humanizeTimestamps", () => {
  it("writes service times like the rest of the app", () => {
    const shown = humanizeTimestamps("The grant ends at 2026-12-22T11:54:04.192Z.");
    expect(shown).not.toContain("T11:54");
    expect(shown).toMatch(/22 Dec 2026, 11:54 UTC/);
    expect(shown.startsWith("The grant ends at ")).toBe(true);
    expect(shown.endsWith(".")).toBe(true);
  });

  it("leaves text without times, and invalid times, alone", () => {
    expect(humanizeTimestamps("Nothing here.")).toBe("Nothing here.");
    expect(humanizeTimestamps("Bad 2026-13-45T99:99:99Z.")).toBe("Bad 2026-13-45T99:99:99Z.");
  });
});

describe("sentenceCase", () => {
  it("capitalises the first letter only", () => {
    expect(sentenceCase("read a table definition on accounts.")).toBe(
      "Read a table definition on accounts.",
    );
    expect(sentenceCase("Already fine")).toBe("Already fine");
    expect(sentenceCase("")).toBe("");
  });
});
