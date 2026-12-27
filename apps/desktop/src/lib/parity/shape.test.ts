import { describe, expect, it } from "vitest";
import { differences, shapeOf } from "./shape";

describe("shapeOf", () => {
  it("drops ids, times and text but keeps variants and codes", () => {
    expect(
      shapeOf({ id: "con_1", at: "2026-12-22T10:00:00Z", status: { kind: "connected" }, n: 3 }),
    ).toEqual({ at: "string", id: "string", n: "number", status: { kind: '"connected"' } });
    expect(shapeOf({ code: "NOT_FOUND", message: "No such thing." })).toEqual({
      code: '"NOT_FOUND"',
      message: "string",
    });
  });

  it("merges the elements of a list and marks keys only some have", () => {
    expect(shapeOf([{ a: 1 }, { a: "x", b: true }])).toEqual([
      { a: "number|string", "b?": "boolean" },
    ]);
    expect(shapeOf([])).toEqual([]);
  });

  it("does not keep variants inside lists, where they follow the data", () => {
    expect(shapeOf([{ kind: "a" }, { kind: "b" }])).toEqual([{ kind: "string" }]);
  });
});

describe("differences", () => {
  it("is empty for the same shape", () => {
    expect(differences(shapeOf({ a: [1, 2], b: null }), shapeOf({ a: [3], b: null }))).toEqual([]);
  });

  it("names the path of a missing key and a changed type", () => {
    const found = differences(shapeOf({ a: 1, b: { c: "x" } }), shapeOf({ b: { c: 2 }, d: true }));
    expect(found.map((d) => d.path).sort()).toEqual(["$.a", "$.b.c", "$.d"]);
  });

  it("reports a list that only one side fills", () => {
    const [none, one] = [shapeOf({ rows: [] }), shapeOf({ rows: [{ a: 1 }] })];
    expect(differences(none, none)).toEqual([]);
    expect(differences(none, one).map((d) => d.path)).toEqual(["$.rows[]"]);
    expect(differences(one, none).map((d) => d.path)).toEqual(["$.rows[]"]);
  });

  it("reports lists whose elements have different required keys", () => {
    expect(differences(shapeOf([{ a: 1 }]), shapeOf([{ b: 1 }])).map((d) => d.path)).toEqual([
      "$[].a",
      "$[].b",
    ]);
  });

  it("accepts a key that only some elements have", () => {
    expect(differences(shapeOf([{ a: 1 }, { a: 2, b: 1 }]), shapeOf([{ a: 1, b: 2 }]))).toEqual([]);
  });

  it("accepts a nullable value on either side", () => {
    expect(differences(shapeOf([{ a: null }, { a: 1 }]), shapeOf([{ a: 2 }]))).toEqual([]);
  });
});
