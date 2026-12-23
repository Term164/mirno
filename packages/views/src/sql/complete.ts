import { schemaCompletionSource, type SQLNamespace } from "@codemirror/lang-sql";
import type {
  Completion,
  CompletionContext,
  CompletionResult,
  CompletionSource,
} from "@codemirror/autocomplete";
import type { Dialect } from "@mirno/contracts";
import { quoteIdentifier } from "./quote";
import { sqlDialect } from "./theme";

/** Words every supported database accepts. Shown after tables and columns that are in scope. */
const COMMON = [
  "SELECT",
  "FROM",
  "WHERE",
  "GROUP BY",
  "ORDER BY",
  "HAVING",
  "LIMIT",
  "OFFSET",
  "DISTINCT",
  "AS",
  "AND",
  "OR",
  "NOT",
  "IN",
  "IS",
  "NULL",
  "LIKE",
  "BETWEEN",
  "EXISTS",
  "CASE",
  "WHEN",
  "THEN",
  "ELSE",
  "END",
  "JOIN",
  "LEFT JOIN",
  "RIGHT JOIN",
  "INNER JOIN",
  "CROSS JOIN",
  "ON",
  "USING",
  "UNION",
  "UNION ALL",
  "INTERSECT",
  "EXCEPT",
  "WITH",
  "ASC",
  "DESC",
  "COUNT",
  "SUM",
  "AVG",
  "MIN",
  "MAX",
  "COALESCE",
  "NULLIF",
  "CAST",
  "TRUE",
  "FALSE",
  "INSERT INTO",
  "VALUES",
  "UPDATE",
  "SET",
  "DELETE FROM",
  "CREATE TABLE",
  "ALTER TABLE",
  "DROP TABLE",
  "EXPLAIN",
];

const SPECIFIC: Record<Dialect, readonly string[]> = {
  sqlite: [
    "FULL JOIN",
    "GLOB",
    "PRAGMA",
    "VACUUM",
    "ATTACH",
    "DETACH",
    "INDEXED BY",
    "WITHOUT ROWID",
    "RETURNING",
    "REPLACE",
    "EXCEPT",
    "ON CONFLICT",
    "STRFTIME",
    "DATE",
    "DATETIME",
    "TYPEOF",
    "IFNULL",
    "SUBSTR",
    "INSTR",
    "LENGTH",
    "LOWER",
    "UPPER",
    "ROUND",
    "ABS",
    "RANDOM",
    "GROUP_CONCAT",
    "JSON_EXTRACT",
    "ROW_NUMBER",
    "OVER",
    "PARTITION BY",
  ],
  postgres: [
    "FULL JOIN",
    "ILIKE",
    "RETURNING",
    "LATERAL",
    "DISTINCT ON",
    "FILTER",
    "OVER",
    "PARTITION BY",
    "ROW_NUMBER",
    "NOW",
    "DATE_TRUNC",
    "EXTRACT",
    "TO_CHAR",
    "STRING_AGG",
    "ARRAY_AGG",
    "GENERATE_SERIES",
    "JSONB_BUILD_OBJECT",
    "ON CONFLICT",
    "ANALYZE",
    "SHOW",
    "INTERVAL",
  ],
  mysql: [
    "REPLACE",
    "SHOW",
    "DESCRIBE",
    "USE",
    "STRAIGHT_JOIN",
    "ON DUPLICATE KEY UPDATE",
    "GROUP_CONCAT",
    "IFNULL",
    "NOW",
    "DATE_FORMAT",
    "DATE_ADD",
    "DATE_SUB",
    "CONCAT",
    "OVER",
    "PARTITION BY",
    "ROW_NUMBER",
    "JSON_EXTRACT",
  ],
};

/** The words offered for a dialect. A word the database would reject is never listed. */
export function keywordsFor(dialect: Dialect): string[] {
  return [...new Set([...COMMON, ...SPECIFIC[dialect]])].sort();
}

const KEYWORD_RANK = -10;
const SCHEMA_RANK = 10;
const SCOPE_RANK = 5;

type Columns = readonly string[];

const RESERVED = new Set(COMMON.flatMap((words) => words.split(" ")));

/**
 * How a name from the database is written into the query. Names come from other people's schemas,
 * so anything that is not a plain word is quoted and cannot add SQL of its own.
 */
function insertable(dialect: Dialect, name: string): string {
  const plain = dialect === "postgres" ? /^[a-z_][a-z_\d]*$/ : /^[a-z_][a-z_\d]*$/i;
  return plain.test(name) && !RESERVED.has(name.toUpperCase())
    ? name
    : quoteIdentifier(dialect, name);
}

/** Column names by table, optionally grouped by schema. Every key is a name, whatever it says. */
export type SchemaNames = Columns | { readonly [name: string]: SchemaNames };

const isColumns = (node: SchemaNames): node is Columns => Array.isArray(node);

/** Every table, schema and column name, as the database spells it. */
function namesIn(schema: SchemaNames, names = new Set<string>()): Set<string> {
  if (isColumns(schema)) {
    for (const column of schema) names.add(column);
  } else {
    for (const [name, child] of Object.entries(schema)) {
      names.add(name);
      namesIn(child, names);
    }
  }
  return names;
}

/** The library splits keys at dots, so a dot that belongs to a name is escaped first. */
function forLibrary(schema: SchemaNames): SQLNamespace {
  if (isColumns(schema)) return [...schema];
  return Object.fromEntries(
    Object.entries(schema).map(([name, child]) => [name.replace(/\./g, "\\."), forLibrary(child)]),
  );
}

function flatten(schema: SchemaNames, defaultSchema?: string): Map<string, Columns> {
  const tables = new Map<string, Columns>();
  const visit = (node: SchemaNames, path: string[]): void => {
    if (isColumns(node)) {
      tables.set(path.join(".").toLowerCase(), node);
      if (path.length > 1 && path[0] === defaultSchema)
        tables.set(path.slice(1).join(".").toLowerCase(), node);
      return;
    }
    for (const [name, child] of Object.entries(node)) visit(child, [...path, name]);
  };
  visit(schema, []);
  return tables;
}

/** The statement around the cursor, so a table named in another statement is not in scope. */
function statementAround(text: string, pos: number): string {
  const start = text.lastIndexOf(";", Math.max(0, pos - 1)) + 1;
  const end = text.indexOf(";", pos);
  return text.slice(start, end < 0 ? text.length : end);
}

/** Tables named after FROM or JOIN in the current statement. */
export function tablesInScope(text: string, pos: number, known: Map<string, Columns>): string[] {
  const found: string[] = [];
  const pattern = /\b(?:from|join)\s+["`]?([\w$]+(?:\.[\w$]+)?)["`]?/gi;
  for (const match of statementAround(text, pos).matchAll(pattern)) {
    const name = (match[1] ?? "").toLowerCase();
    if (known.has(name) && !found.includes(name)) found.push(name);
  }
  return found;
}

/**
 * Suggestions for the SQL editor. Tables, views and columns in scope come first. Keywords follow,
 * limited to words the connected database accepts.
 */
export function sqlCompletion(
  dialect: Dialect,
  schema: SchemaNames,
  defaultSchema?: string,
): CompletionSource {
  const entities = schemaCompletionSource({
    dialect: sqlDialect(dialect),
    schema: forLibrary(schema),
    ...(defaultSchema ? { defaultSchema } : {}),
  });
  const known = flatten(schema, defaultSchema);
  const names = namesIn(schema);
  if (defaultSchema) names.add(defaultSchema);
  const words: Completion[] = keywordsFor(dialect).map((label) => ({
    label,
    type: "keyword",
    boost: KEYWORD_RANK,
  }));
  return (
    context: CompletionContext,
  ): CompletionResult | null | Promise<CompletionResult | null> => {
    const found = entities(context);
    const typed = context.matchBefore(/[\w$]+$/);
    const qualified = context.matchBefore(/[\w$]+\.[\w$]*$/) !== null;
    const withWords = (result: CompletionResult | null): CompletionResult | null => {
      const open = result ? context.state.sliceDoc(result.from, result.from + 1) : "";
      const quote = /["`]/.test(open) ? open : "";
      // Inside an open quote the library wraps each label in that quote without escaping it. The
      // wrapping is taken off again, so the text inserted is always quoted by one rule.
      const nameOf = (label: string): string =>
        quote && !names.has(label) ? label.slice(1, -1) : label;
      const options: Completion[] = (result?.options ?? []).map((o) => {
        const name = nameOf(o.label);
        // An alias comes from the query itself. Everything else is a name from the database.
        const alias = o.type === "constant" && !names.has(name);
        return {
          ...o,
          ...(alias
            ? {}
            : { apply: quote ? quoteIdentifier(dialect, name) : insertable(dialect, name) }),
          boost: (o.boost ?? 0) + SCHEMA_RANK,
        };
      });
      if (qualified) return result ? { ...result, options } : null;
      for (const table of tablesInScope(context.state.doc.toString(), context.pos, known)) {
        for (const column of known.get(table) ?? []) {
          options.push({
            label: quote ? `${quote}${column}${quote}` : column,
            apply: quote ? quoteIdentifier(dialect, column) : insertable(dialect, column),
            type: "property",
            detail: table,
            boost: SCHEMA_RANK + SCOPE_RANK,
          });
        }
      }
      if (quote && result) return { ...result, options };
      if (!typed && !context.explicit) return result ? { ...result, options } : null;
      const from = result?.from ?? typed?.from ?? context.pos;
      return {
        from,
        options: [...options, ...words],
        validFor: /^[\w$]*$/,
      };
    };
    return found instanceof Promise ? found.then(withWords) : withWords(found);
  };
}
