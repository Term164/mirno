import type { Dialect } from "@mirno/contracts";

/** A name written so the database reads it as one name, whatever it contains. */
export function quoteIdentifier(dialect: Dialect, name: string): string {
  if (dialect === "mysql") return `\`${name.replace(/`/g, "``")}\``;
  return `"${name.replace(/"/g, '""')}"`;
}
