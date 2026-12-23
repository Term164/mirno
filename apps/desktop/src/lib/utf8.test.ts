import { describe, expect, it } from "vitest";
import { locateStatements, statementAt } from "./statements";
import { byteOffsetToIndex, indexToByteOffset, utf8Length } from "./utf8";

describe("utf8 offsets", () => {
  it("counts bytes, not UTF-16 units", () => {
    expect(utf8Length("abc")).toBe(3);
    expect(utf8Length("čšž")).toBe(6);
    expect(utf8Length("😀")).toBe(4);
  });

  it("converts byte offsets to UTF-16 indexes across Slovenian letters and emoji", () => {
    const text = "SELECT 'čaj 😀'; SELECT 2;";
    const secondByte = utf8Length("SELECT 'čaj 😀'; ");
    const index = byteOffsetToIndex(text, secondByte);
    expect(text.slice(index)).toBe("SELECT 2;");
    expect(indexToByteOffset(text, index)).toBe(secondByte);
  });

  it("round trips every character boundary", () => {
    const text = "a čšž 😀 b";
    for (let i = 0; i <= text.length; i += 1) {
      if (
        i > 0 &&
        i < text.length &&
        text.charCodeAt(i - 1) >= 0xd800 &&
        text.charCodeAt(i - 1) <= 0xdbff
      )
        continue;
      expect(byteOffsetToIndex(text, indexToByteOffset(text, i))).toBe(i);
    }
  });

  it("clamps offsets outside the text", () => {
    expect(byteOffsetToIndex("abc", 99)).toBe(3);
    expect(byteOffsetToIndex("abc", -4)).toBe(0);
  });
});

describe("statements", () => {
  const text = "SELECT 'č';\n\nSELECT '😀';  \nSELECT 3";
  const spans = [
    {
      start: 0,
      end: utf8Length("SELECT 'č';"),
      classification: { kind: "read" as const, parameters: 0 },
    },
    {
      start: utf8Length("SELECT 'č';\n\n"),
      end: utf8Length("SELECT 'č';\n\nSELECT '😀';"),
      classification: { kind: "read" as const, parameters: 0 },
    },
    {
      start: utf8Length("SELECT 'č';\n\nSELECT '😀';  \n"),
      end: utf8Length(text),
      classification: { kind: "read" as const, parameters: 0 },
    },
  ];
  const located = locateStatements(text, spans);

  it("converts spans to editor ranges", () => {
    expect(located.map((s) => s.sql)).toEqual(["SELECT 'č';", "SELECT '😀';", "SELECT 3"]);
    expect(text.slice(located[1]!.from, located[1]!.to)).toBe("SELECT '😀';");
  });

  it("picks the statement under the caret", () => {
    expect(statementAt(located, 3)?.sql).toBe("SELECT 'č';");
    expect(statementAt(located, located[1]!.from + 4)?.sql).toBe("SELECT '😀';");
    expect(statementAt(located, text.length)?.sql).toBe("SELECT 3");
  });

  it("gives a caret in the gap to the statement before it", () => {
    expect(statementAt(located, located[0]!.to + 1)?.sql).toBe("SELECT 'č';");
  });

  it("returns null when there is nothing to run", () => {
    expect(statementAt([], 0)).toBeNull();
    expect(
      locateStatements("   ", [
        { start: 0, end: 3, classification: { kind: "read", parameters: 0 } },
      ]),
    ).toEqual([]);
  });
});
