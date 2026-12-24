import { describe, expect, it } from "vitest";
import { sqlOnOneLine } from "../src/sql/theme";

const words = (sql: string) =>
  sqlOnOneLine(sql, "sqlite").map(({ text, style }) => [
    text.trim(),
    /syntax-(\w+)/.exec(style?.color ?? "")?.[1] ?? null,
  ]);
const joined = (sql: string) =>
  sqlOnOneLine(sql, "sqlite")
    .map((token) => token.text)
    .join("");

describe("SQL on one line", () => {
  it("keeps every word, with one space between", () => {
    expect(joined('SELECT *\n  FROM "accounts"\n\tLIMIT 100;\n')).toBe(
      'SELECT * FROM "accounts" LIMIT 100;',
    );
    expect(joined("")).toBe("");
    expect(sqlOnOneLine("SELECT\n 1", null)).toEqual([{ text: "SELECT 1", style: null }]);
  });

  it("has the colours of the editor", () => {
    const found = words("SELECT 'a', 12 FROM accounts");
    expect(found).toContainEqual(["SELECT", "keyword"]);
    expect(found).toContainEqual(["'a'", "string"]);
    expect(found).toContainEqual(["12", "number"]);
    expect(found).toContainEqual(["accounts", null]);
  });

  it("ends a comment where its line ended", () => {
    const found = words("SELECT 1 -- one\nFROM accounts");
    expect(found).toContainEqual(["-- one", "comment"]);
    expect(found).toContainEqual(["FROM", "keyword"]);
  });
});
