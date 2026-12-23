import { defaults, type Dialect } from "@mirno/contracts";
import { quoteIdentifier } from "@mirno/views/plain";

/** "schema.name", the key a table goes by in lists, selections and grants. */
export const tableKey = (table: { schema: string; name: string }): string =>
  `${table.schema}.${table.name}`;

/** A first look at a table. SQLite exposes the logical schema as main, so it is left out there. */
export function previewQuery(
  dialect: Dialect,
  schema: string,
  table: string,
  limit: number = defaults.explorer.previewRows,
): string {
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
