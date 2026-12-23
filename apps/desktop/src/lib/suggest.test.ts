import type { ResultColumn } from "@mirno/contracts";
import { describe, expect, it } from "vitest";
import { suggestChart } from "./suggest";

const col = (id: string, type: ResultColumn["type"]): ResultColumn => ({
  id,
  name: id,
  type,
  databaseType: "",
});

describe("suggestChart", () => {
  it("draws a line over a date with one line for each text value", () => {
    const spec = suggestChart([
      col("week_start", "date"),
      col("country", "text"),
      col("signups", "int"),
    ]);
    expect(spec).toMatchObject({
      chart: "line",
      xColumnId: "week_start",
      yColumnId: "signups",
      seriesColumnId: "country",
    });
  });

  it("draws bars for a label and a number", () => {
    const spec = suggestChart([col("country", "text"), col("signups", "int")]);
    expect(spec?.chart).toBe("bar");
    expect(spec?.seriesColumnId).toBeUndefined();
  });

  it("gives up when there is no number or no label", () => {
    expect(suggestChart([col("a", "text"), col("b", "text")])).toBeNull();
    expect(suggestChart([col("a", "int")])).toBeNull();
  });
});
