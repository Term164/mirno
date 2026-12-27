import { describe, expect, it } from "vitest";
import { sameStatement } from "./sql";

describe("SQL that is looked at", () => {
  it("is the same with and without what ends a statement", () => {
    expect(sameStatement("SELECT 1", "SELECT 1;\n")).toBe(true);
    expect(sameStatement("SELECT 1", "SELECT 2;")).toBe(false);
    // Space inside a text counts, so only the ends are left out.
    expect(sameStatement("SELECT 'a  b'", "SELECT 'a b'")).toBe(false);
  });
});
