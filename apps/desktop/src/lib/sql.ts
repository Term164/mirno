import type { Dialect } from "@mirno/contracts";

export function quoteIdentifier(dialect: Dialect, name: string): string {
  if (dialect === "mysql") return `\`${name.replace(/`/g, "``")}\``;
  return `"${name.replace(/"/g, '""')}"`;
}

/** A first look at a table. SQLite exposes the logical schema as main, so it is left out there. */
export function previewQuery(dialect: Dialect, schema: string, table: string, limit = 100): string {
  const name =
    dialect === "sqlite"
      ? quoteIdentifier(dialect, table)
      : `${quoteIdentifier(dialect, schema)}.${quoteIdentifier(dialect, table)}`;
  return `SELECT *\nFROM ${name}\nLIMIT ${limit};`;
}

/** Schema for CodeMirror completion: schema, then table, then column names. */
export function completionSchema(
  tables: readonly { schema: string; name: string; columns: readonly { name: string }[] }[],
): { schema: Record<string, Record<string, string[]>>; defaultSchema: string | undefined } {
  const schema: Record<string, Record<string, string[]>> = {};
  for (const table of tables) {
    const bucket = (schema[table.schema] ??= {});
    bucket[table.name] = table.columns.map((c) => c.name);
  }
  return { schema, defaultSchema: tables[0]?.schema };
}
