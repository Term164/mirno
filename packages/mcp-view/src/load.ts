/** Gets a result for the view, page by page. */

import type { Cell, ResultColumn, ViewTicket } from "@mirno/contracts";
import {
  buildChartModel,
  ColumnTypeScanner,
  type ChartBuild,
  type ChartModel,
  type SeriesModel,
} from "@mirno/views/plain";
import { parsePage, type CheckedPage, type Failure } from "./model";

export type ReadPage = (ticket: ViewTicket, page: number) => Promise<unknown>;

/** The charts this view draws by itself, without the library that Mirno's own window has. */
export type ComparedModel = SeriesModel & { type: "bar" | "line" };
export type ViewModel = ComparedModel | Extract<ChartModel, { type: "number" }>;
type ViewChart = { kind: "ok"; model: ViewModel } | Extract<ChartBuild, { kind: "refused" }>;

const isCompared = (model: ChartModel): model is ComparedModel =>
  model.type === "bar" || model.type === "line";

function drawable(built: ChartBuild): ViewChart {
  if (built.kind === "refused") return built;
  const { model } = built;
  if (model.type === "number") return { kind: "ok", model };
  if (isCompared(model)) return { kind: "ok", model };
  return {
    kind: "refused",
    reason: "This kind of chart is only drawn in Mirno. The table has the same rows.",
  };
}

export interface ViewResult extends Omit<CheckedPage["result"], "chart" | "columns"> {
  artifactId: string | null;
  /** With the type read from the values where the database gave none. */
  columns: ResultColumn[];
  /** Every row when there is a chart. Otherwise those of the first page. */
  rows: Cell[][];
  chart: ViewChart | null;
}

/**
 * The table shows the first rows only, so one page is enough for it. A chart needs them all. An
 * agent's result is small, so that is a handful of pages.
 */
export async function loadResult(
  ticket: ViewTicket,
  read: ReadPage,
): Promise<{ kind: "result"; result: ViewResult } | Failure> {
  const first = parsePage(await read(ticket, 0));
  if (first.kind !== "page") return first;
  const { result, artifactId, pages } = first.page;
  const rows = [...first.page.rows];
  if (result.chart) {
    for (let number = 1; number < pages; number += 1) {
      const next = parsePage(await read(ticket, number));
      if (next.kind !== "page") return next;
      if (next.page.rows.some((row) => row.length !== result.columns.length)) {
        return { kind: "unsupported", message: "The result could not be read." };
      }
      for (const row of next.page.rows) rows.push(row);
    }
  }
  const scanner = new ColumnTypeScanner(result.columns);
  scanner.update({ loadedCount: rows.length, rowAt: (index) => rows[index] });
  const { chart, ...rest } = result;
  return {
    kind: "result",
    result: {
      ...rest,
      artifactId,
      columns: scanner.columns(),
      rows,
      chart:
        chart &&
        drawable(
          buildChartModel(chart, result.columns, rows, {
            totalRows: result.rowCount,
            truncated: result.truncated,
          }),
        ),
    },
  };
}
