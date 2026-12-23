import type { ViewPage } from "@mirno/contracts";

export const columns = [
  { id: "country", name: "country", type: "text", databaseType: "TEXT" },
  { id: "change", name: "absolute_change", type: "int", databaseType: "INTEGER" },
];

export function text(v: string) {
  return { t: "text", v, truncated: false, bytes: v.length };
}

export const rows = [
  [text("Slovenia"), { t: "int", v: "19" }],
  [text("Italy"), { t: "int", v: "5" }],
  [text("Austria"), { t: "int", v: "-3" }],
];

export function envelope(change: Record<string, unknown> = {}): Record<string, unknown> {
  return {
    schema: "mirno.result/1",
    sample: true,
    title: "Signups",
    target: {
      name: "Production",
      project: "Lumen",
      environment: "production",
      permission: "readOnly",
      snapshotAt: null,
    },
    sql: "SELECT 1",
    params: [{ label: "from", type: "text", value: text("2026-12-07") }],
    note: null,
    executedAt: "2026-12-22T09:00:00Z",
    columns,
    rowCount: 3,
    truncated: false,
    chart: {
      chart: "bar",
      xColumnId: "country",
      yColumnId: "change",
      title: "Change",
      measure: "Absolute change",
    },
    view: "chart",
    ...change,
  };
}

/** The answer to `read_view`. */
export function answer(
  result: unknown = envelope(),
  change: Partial<Record<keyof ViewPage, unknown>> = {},
) {
  const page = { result, artifactId: "art_1", page: 0, pages: 1, rows, ...change };
  return { content: [{ type: "text", text: "." }], _meta: { "mirno/page": page } };
}

export const failed = {
  isError: true,
  content: [{ type: "text", text: "Access to this result ended." }],
  structuredContent: {
    error: { code: "PERMISSION_DENIED", message: "Access to this result ended." },
  },
};
