import { describe, expect, it } from "vitest";
import { loadResult, type ReadPage, type ViewResult } from "../src/load";
import { answer, envelope, failed, rows, text } from "./fixtures";

/** Serves the pages in turn and keeps what was asked. */
function server(...answers: unknown[]) {
  const asked: [string, number][] = [];
  const read: ReadPage = async (ticket, page) => {
    asked.push([ticket, page]);
    return answers[page];
  };
  return { asked, read };
}

async function loaded(read: ReadPage): Promise<ViewResult> {
  const out = await loadResult("vtk_1", read);
  if (out.kind !== "result") throw new Error(`expected a result, got ${out.kind}`);
  return out.result;
}

const int = (v: number) => ({ t: "int", v: String(v) });

describe("loadResult", () => {
  it("draws a chart from every page", async () => {
    const result = envelope({ rowCount: 5 });
    const more = [
      [text("Spain"), int(2)],
      [text("France"), int(40)],
    ];
    const { asked, read } = server(
      answer(result, { pages: 2 }),
      answer(result, { page: 1, pages: 2, rows: more }),
    );
    const { chart, rows: all } = await loaded(read);
    expect(asked).toEqual([
      ["vtk_1", 0],
      ["vtk_1", 1],
    ]);
    expect(all).toHaveLength(5);
    if (chart?.kind !== "ok" || chart.model.type === "number") throw new Error("expected bars");
    expect(chart.model.categories).toEqual(["France", "Slovenia", "Italy", "Spain", "Austria"]);
    expect(chart.model.notes).toEqual([]);
  });

  it("asks for one page when there is only a table", async () => {
    const result = envelope({ chart: null, view: "table", rowCount: 900 });
    const { asked, read } = server(answer(result, { pages: 4 }));
    const table = await loaded(read);
    expect(asked).toHaveLength(1);
    expect(table).toMatchObject({ chart: null, rowCount: 900, artifactId: "art_1" });
  });

  /** SQLite gives a computed column no type. The values say what it is. */
  it("charts a column the database gave no type", async () => {
    const columns = [
      { id: "country", name: "country", type: "text", databaseType: "" },
      { id: "change", name: "change", type: "unknown", databaseType: "" },
    ];
    const { chart, columns: shown } = await loaded(server(answer(envelope({ columns }))).read);
    expect(chart?.kind).toBe("ok");
    expect(shown[1]?.type).toBe("int");
  });

  it("says why a chart cannot be drawn and keeps the rows", async () => {
    const twice = [...rows, rows[0]];
    const { chart, rows: kept } = await loaded(
      server(answer(envelope({ rowCount: 4 }), { rows: twice })).read,
    );
    if (chart?.kind !== "refused") throw new Error("expected a refusal");
    expect(chart.reason).toContain("More than one row");
    expect(kept).toHaveLength(4);
  });

  it("shows a result with no rows as an empty table", async () => {
    const result = envelope({ rowCount: 0 });
    const { asked, read } = server(answer(result, { pages: 0, rows: [] }));
    const { chart, rows: none, columns } = await loaded(read);
    expect(asked).toHaveLength(1);
    expect(none).toEqual([]);
    expect(columns).toHaveLength(2);
    expect(chart?.kind).toBe("refused");
  });

  it("ends with the first failure", async () => {
    const { read } = server(answer(envelope({ rowCount: 5 }), { pages: 2 }), failed);
    expect(await loadResult("vtk_1", read)).toMatchObject({
      kind: "error",
      code: "PERMISSION_DENIED",
    });
    const other = server(answer(envelope(), { pages: 2 }), {});
    expect((await loadResult("vtk_1", other.read)).kind).toBe("unsupported");
  });
});
