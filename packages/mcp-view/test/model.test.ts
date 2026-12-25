import { describe, expect, it } from "vitest";
import { valueAxis } from "@mirno/views/plain";
import { axisDate, compactNumber, describeCell } from "../src/format";
import { failureOf, parseAnswer, parsePage } from "../src/model";
import { answer, columns, envelope, failed, rows, text } from "./fixtures";

describe("parseAnswer", () => {
  it("finds the ticket where no model reads", () => {
    const shown = { content: [{ type: "text", text: "Shown." }], _meta: { "mirno/ticket": "vtk" } };
    expect(parseAnswer(shown)).toEqual({ kind: "ticket", ticket: "vtk" });
  });

  it("turns a tool error into an error state with its code", () => {
    expect(parseAnswer(failed)).toEqual({
      kind: "error",
      message: "Access to this result ended.",
      code: "PERMISSION_DENIED",
    });
    const plain = { isError: true, content: [{ type: "text", text: "Nope." }] };
    expect(parseAnswer(plain)).toEqual({ kind: "error", message: "Nope.", code: null });
  });

  it("has nothing to show without a ticket", () => {
    for (const other of ["result", { content: [] }, { _meta: { "mirno/ticket": 3 } }])
      expect(parseAnswer(other).kind).toBe("unsupported");
  });
});

describe("parsePage", () => {
  it("reads a page", () => {
    const read = parsePage(answer());
    if (read.kind !== "page") throw new Error(read.kind);
    expect(read.page).toMatchObject({ artifactId: "art_1", page: 0, pages: 1, rows });
    expect(read.page.result).toMatchObject({ title: "Signups", rowCount: 3, view: "chart" });
    expect(read.page.result.params).toHaveLength(1);
  });

  it("passes an error on", () => {
    expect(parsePage(failed)).toMatchObject({ kind: "error", code: "PERMISSION_DENIED" });
  });

  const target = (change: object) => ({ ...(envelope()["target"] as object), ...change });

  it.each([
    ["no page", { content: [], _meta: {} }],
    ["another schema", answer(envelope({ schema: "other/1" }))],
    ["rows missing", answer(envelope(), { rows: null })],
    ["a row of the wrong width", answer(envelope(), { rows: [[text("x")]] })],
    ["a cell that is not a cell", answer(envelope(), { rows: [[text("x"), { t: "int" }]] })],
    ["pages that are not a number", answer(envelope(), { pages: "2" })],
    ["a row count below zero", answer(envelope({ rowCount: -1 }))],
    ["an unknown environment", answer(envelope({ target: target({ environment: "staging" }) }))],
    ["a name every object has", answer(envelope({ target: target({ environment: "toString" }) }))],
    ["an unknown permission", answer(envelope({ target: target({ permission: "all" }) }))],
    ["duplicate column ids", answer(envelope({ columns: [columns[0], columns[0]] }))],
    ["params of the wrong shape", answer(envelope({ params: "nope" }))],
    ["a param that is not a cell", answer(envelope({ params: [{ label: "a", type: "text" }] }))],
    ["not an object at all", "result"],
  ])("refuses %s", (_name, value) => {
    expect(parsePage(value).kind).toBe("unsupported");
  });

  it("accepts every environment and permission", () => {
    for (const environment of ["local", "sandbox", "productionDump", "production", "unclassified"])
      expect(parsePage(answer(envelope({ target: target({ environment }) }))).kind).toBe("page");
    for (const permission of ["readOnly", "reviewChanges", "restricted"])
      expect(parsePage(answer(envelope({ target: target({ permission }) }))).kind).toBe("page");
  });
});

it("tells a call that failed from one that did not", () => {
  expect(failureOf({ content: [] })).toBeNull();
  expect(failureOf(failed)?.code).toBe("PERMISSION_DENIED");
  expect(failureOf(undefined)).not.toBeNull();
});

describe("the value axis", () => {
  it("has round numbers and zero", () => {
    expect(valueAxis([3, 67], 4).ticks).toEqual([0, 20, 40, 60, 80]);
    expect(valueAxis([-30, 67], 4)).toMatchObject({ low: -50, high: 75 });
    expect(valueAxis([0], 4)).toMatchObject({ low: 0, high: 1 });
    expect(valueAxis([], 4).high).toBe(1);
  });
});

describe("display text", () => {
  it("tells NULL from an empty string", () => {
    const column = { id: "a", name: "name", type: "text" as const, databaseType: "" };
    expect(describeCell({ t: "null" }, column).kind).toBe("null");
    expect(describeCell({ t: "text", v: "", truncated: false, bytes: 0 }, column).kind).toBe(
      "empty",
    );
    expect(
      describeCell({ t: "text", v: "x", truncated: true, bytes: 9000 }, column).truncated,
    ).toBe(true);
  });

  it("shows the same cell text as the window", () => {
    const column = { id: "a", name: "blob", type: "bytes" as const, databaseType: "" };
    expect(describeCell({ t: "bytes", size: 2048 }, column).text).toBe("binary \u00b7 2.00 KiB");
    const sku = { id: "s", name: "sku", type: "int" as const, databaseType: "" };
    expect(describeCell({ t: "int", v: "5" }, sku).numeric).toBe(false);
  });

  it("right-aligns quantities and left-aligns identifiers", () => {
    const quantity = { id: "q", name: "signups", type: "int" as const, databaseType: "" };
    const identifier = { id: "i", name: "account_id", type: "int" as const, databaseType: "" };
    expect(describeCell({ t: "int", v: "5" }, quantity).numeric).toBe(true);
    expect(describeCell({ t: "int", v: "5" }, identifier).numeric).toBe(false);
  });

  it("keeps numbers on an axis short, and dates in UTC", () => {
    expect([1_500_000, -3, 0, 0.25].map(compactNumber)).toEqual(["1.5M", "\u22123", "0", "0.25"]);
    expect(axisDate("2026-10-26")).toBe("26 Oct");
    expect(axisDate("not a date")).toBe("not a date");
  });
});
