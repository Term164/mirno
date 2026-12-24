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

/** Whether two texts are one statement. What ran is kept without the semicolon that ended it. */
export function sameStatement(a: string, b: string): boolean {
  const bare = (sql: string) => sql.replace(/[\s;]+$/, "").trimStart();
  return bare(a) === bare(b);
}

/** SQL as a single line, to be looked at. It is not the text that runs. */
export const oneLine = (sql: string): string => sql.replace(/\s+/g, " ").trim();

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
