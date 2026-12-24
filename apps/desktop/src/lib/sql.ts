/** "schema.name", the key a table goes by in lists, selections and grants. */
export const tableKey = (table: { schema: string; name: string }): string =>
  `${table.schema}.${table.name}`;

/** Whether two texts are one statement. What ran is kept without the semicolon that ended it. */
export function sameStatement(a: string, b: string): boolean {
  const bare = (sql: string) => sql.replace(/[\s;]+$/, "").trimStart();
  return bare(a) === bare(b);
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
