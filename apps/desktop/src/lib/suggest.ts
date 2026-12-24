import {
  defaults,
  type Catalog,
  type ChartSpec,
  type Provider,
  type ResultColumn,
} from "@mirno/contracts";

const isNumeric = (c: ResultColumn) =>
  c.type === "int" || c.type === "decimal" || c.type === "float";
const isTemporal = (c: ResultColumn) => c.type === "date" || c.type === "timestamp";
const looksLikeIdentifier = (c: ResultColumn) => /(^|_)(id|key|code|uuid)$/i.test(c.name);

/** A starting chart for a result, or null when no honest chart exists. The person can change it. */
export function suggestChart(columns: readonly ResultColumn[], rows: number): ChartSpec | null {
  const measure = columns.find((c) => isNumeric(c) && !looksLikeIdentifier(c));
  if (!measure) return null;
  const base = { yColumnId: measure.id, measure: measure.name };
  if (rows === 1) return { ...base, chart: "number", title: measure.name };
  const time = columns.find(isTemporal);
  const label = columns.find((c) => c !== measure && (c.type === "text" || c.type === "bool"));
  const x = time ?? label;
  if (!x) return { ...base, chart: "histogram", title: `How ${measure.name} spreads` };
  // A line over time with a text column left over draws one line for each value in it.
  const series = time
    ? columns.find((c) => c !== measure && c !== time && (c.type === "text" || c.type === "bool"))
    : undefined;
  return {
    ...base,
    chart: time ? "line" : "bar",
    ...(series ? { seriesColumnId: series.id } : {}),
    xColumnId: x.id,
    title: `${measure.name} by ${x.name}`,
  };
}

/**
 * Questions an empty thread can offer: those the provider is made for, or else some built only from
 * tables the person may see.
 */
export function suggestQuestions(
  provider: Provider | null,
  catalog: Catalog | null,
  limit = defaults.agentPane.suggestedQuestions,
): string[] {
  if (provider && provider.examples.length > 0) return provider.examples.slice(0, limit);
  if (!catalog) return [];
  const tables = catalog.tables.filter((t) => t.kind === "table");
  const out: string[] = [];
  for (const table of tables) {
    if (out.length >= limit) break;
    const hasTime = table.columns.some((c) => /(_at|date|time)$/i.test(c.name));
    out.push(
      hasTime
        ? `How many rows were added to ${table.name} each week?`
        : `What does ${table.name} contain?`,
    );
  }
  return out;
}
