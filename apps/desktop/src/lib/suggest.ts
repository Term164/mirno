import {
  defaults,
  type Catalog,
  type Cell,
  type ChartSpec,
  type Connection,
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

/** Something an agent can be asked: the words on the button, and the question it sends. */
export interface Idea {
  label: string;
  question: string;
}

/** Leaves the choice to the agent. */
export const PICK_A_CHART: Idea = {
  label: "Pick a chart for me",
  question: "Pick the chart that shows the attached tab best, and prepare it.",
};

const valueOf = (cell: Cell | undefined): string | null =>
  !cell || cell.t === "null" ? null : "v" in cell ? String(cell.v) : cell.t;

/** A name that can stand in a sentence. Any other could read as an instruction to the agent. */
const isPlainName = (name: string) => /^[\p{L}_][\p{L}\p{N}_]*$/u.test(name);

/** The catalog's restricted columns. An agent does not hear their names. */
const restrictedNames = (catalog: Catalog): ReadonlySet<string> =>
  new Set(
    catalog.tables.flatMap((table) =>
      table.columns.filter((c) => c.restricted).map((c) => c.name.toLowerCase()),
    ),
  );

/**
 * Charts to ask an agent for, built from the columns of a result and the rows that are loaded.
 * Without the table definitions nothing says which names are restricted, so there are none.
 */
export function chartIdeas(
  columns: readonly ResultColumn[],
  rows: readonly (readonly Cell[])[],
  catalog: Catalog | null,
  limit = defaults.agentPane.suggestedQuestions,
): Idea[] {
  if (!catalog || rows.length < 2) return [];
  const restricted = restrictedNames(catalog);
  const usable = columns.filter(
    (c) => isPlainName(c.name) && !restricted.has(c.name.toLowerCase()) && !looksLikeIdentifier(c),
  );
  const kinds = (column: ResultColumn): number => {
    const at = columns.indexOf(column);
    return new Set(rows.map((row) => valueOf(row[at])).filter((v) => v !== null)).size;
  };
  const measure = usable.find(isNumeric);
  const time = usable.find((c) => isTemporal(c) && kinds(c) > 1);
  const labels = usable
    .filter((c) => c.type === "text" || c.type === "bool")
    .map((column) => ({ column, kinds: kinds(column) }))
    .filter((l) => l.kinds > 1 && l.kinds <= defaults.charts.categoriesMax);
  // The fewer values a text has, the more it is a category. Yes or no says least.
  const rank = (c: ResultColumn) => (c.type === "text" ? 0 : 1);
  // Counting rows says something only where values come up more than once.
  const groups = labels
    .filter((l) => l.kinds * 2 <= rows.length)
    .toSorted((a, b) => rank(a.column) - rank(b.column) || a.kinds - b.kinds);

  const ideas: Idea[] = [];
  if (measure) {
    for (const { column } of labels)
      ideas.push({
        label: `${measure.name} by ${column.name}`,
        question: `Show ${measure.name} by ${column.name} as a chart.`,
      });
    if (time)
      ideas.push({
        label: `${measure.name} over time`,
        question: `Show ${measure.name} over time, by ${time.name}, as a chart.`,
      });
    ideas.push({
      label: `How ${measure.name} spreads`,
      question: `Show how the values of ${measure.name} spread as a chart.`,
    });
  } else {
    if (time)
      ideas.push({
        label: "Rows over time",
        question: `Count the rows over time, by ${time.name}, and show them as a chart.`,
      });
    for (const { column } of groups)
      ideas.push({
        label: `Rows by ${column.name}`,
        question: `Count the rows by ${column.name} and show them as a chart.`,
      });
  }
  return ideas.slice(0, limit);
}

const isSample = (connection: Connection): boolean =>
  connection.userDefined && connection.endpoint === defaults.sample.fileName;

/**
 * Questions an empty thread can offer: those written for the sample or that the provider is made
 * for, or else some built only from tables the person may see.
 */
export function suggestQuestions(
  provider: Provider | null,
  catalog: Catalog | null,
  connection: Connection | null = null,
  limit = defaults.agentPane.suggestedQuestions,
): string[] {
  if (connection && isSample(connection)) return defaults.sample.questions.slice(0, limit);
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
