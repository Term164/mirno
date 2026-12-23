import { describe, expect, it } from "vitest";
import { paramText, parseParamValue } from "./params";

describe("typed parameters", () => {
  it("keeps integers and decimals as exact strings", () => {
    expect(parseParamValue("int", " 9007199254740993 ")).toEqual({
      ok: true,
      cell: { t: "int", v: "9007199254740993" },
    });
    expect(parseParamValue("decimal", "+12.50")).toEqual({
      ok: true,
      cell: { t: "decimal", v: "12.50" },
    });
  });

  it("rejects values of the wrong shape with a sentence", () => {
    for (const [type, input] of [
      ["int", "4.5"],
      ["bool", "maybe"],
      ["date", "22/12/2026"],
      ["uuid", "123"],
      ["json", "{"],
    ] as const) {
      const result = parseParamValue(type, input);
      expect(result.ok).toBe(false);
      if (!result.ok) expect(result.message.length).toBeGreaterThan(5);
    }
  });

  it("flags zoned timestamps", () => {
    expect(parseParamValue("timestamp", "2026-12-22 10:00:00Z")).toMatchObject({
      ok: true,
      cell: { zoned: true },
    });
    expect(parseParamValue("timestamp", "2026-12-22 10:00:00")).toMatchObject({
      ok: true,
      cell: { zoned: false },
    });
  });

  it("distinguishes an empty string from nothing typed", () => {
    expect(parseParamValue("text", "")).toMatchObject({ ok: true, cell: { t: "text", v: "" } });
    expect(paramText(null)).toBe("");
    expect(paramText({ t: "null" })).toBe("");
  });

  it("refuses types that cannot be typed", () => {
    expect(parseParamValue("bytes", "ff").ok).toBe(false);
  });
});
