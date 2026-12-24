import type { ResultColumn } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { providers } from "./testing/lumen";
import { suggestChart, suggestQuestions } from "./suggest";

const col = (id: string, type: ResultColumn["type"]): ResultColumn => ({
  id,
  name: id,
  type,
  databaseType: "",
});

describe("suggestChart", () => {
  it("draws a line over a date with one line for each text value", () => {
    const spec = suggestChart(
      [col("week_start", "date"), col("country", "text"), col("signups", "int")],
      24,
    );
    expect(spec).toMatchObject({
      chart: "line",
      xColumnId: "week_start",
      yColumnId: "signups",
      seriesColumnId: "country",
    });
  });

  it("draws bars for a label and a number", () => {
    const spec = suggestChart([col("country", "text"), col("signups", "int")], 3);
    expect(spec?.chart).toBe("bar");
    expect(spec?.seriesColumnId).toBeUndefined();
  });

  it("shows one row as a number, and numbers without a label by how they spread", () => {
    expect(suggestChart([col("total", "int")], 1)?.chart).toBe("number");
    expect(suggestChart([col("amount", "decimal")], 40)).toMatchObject({
      chart: "histogram",
      yColumnId: "amount",
    });
  });

  it("gives up when there is no number", () => {
    expect(suggestChart([col("a", "text"), col("b", "text")], 5)).toBeNull();
    expect(suggestChart([col("account_id", "int")], 5)).toBeNull();
  });
});

describe("suggestQuestions", () => {
  const provider = providers()[0]!;

  it("offers what a provider with fixed answers can answer, and not more than fits", () => {
    const examples = ["One?", "Two?", "Three?", "Four?"];
    expect(suggestQuestions({ ...provider, examples }, null)).toEqual(["One?", "Two?", "Three?"]);
  });

  it("offers nothing for any other provider until the tables are known", () => {
    expect(suggestQuestions(provider, null)).toEqual([]);
  });
});
