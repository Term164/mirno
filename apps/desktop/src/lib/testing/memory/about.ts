import {
  defaults,
  type Connection,
  type GrantAction,
  type QueryParam,
  type Subject,
  type TableRef,
} from "@mirno/contracts";
import { quoteIdentifier } from "@mirno/views/plain";
import { lumenTables } from "../lumen";
import { disconnected, Failure, notFound } from "./failure";
import type { ScenarioStep, ToolSpec } from "./scenario";
import type { MemoryState } from "./state";

const invalid = (message: string) => new Failure({ code: "INVALID_REQUEST", message });

const wordsOf = (text: string): string[] =>
  text.toLowerCase().match(/[\p{L}_][\p{L}\p{N}_]*/gu) ?? [];

const restrictedNames = new Set(
  lumenTables().flatMap((t) => t.columns.filter((c) => c.restricted).map((c) => c.name)),
);

/** What a person sends goes without a grant. A restricted name never goes. */
function maySend(sql: string, params: readonly QueryParam[], ...words: string[]): void {
  const most = defaults.limits.attachedSqlMaxChars;
  const bound = params.flatMap(({ label, value }) => [
    label,
    value && "v" in value ? String(value.v) : "",
  ]);
  if ([sql, ...bound].reduce((sum, text) => sum + [...text].length, 0) > most)
    throw invalid(
      `This SQL is too long to send to an agent. The most is ${most} characters, with its parameters.`,
    );
  if (
    [sql, ...bound, ...words].some((text) =>
      wordsOf(text).some((word) => restrictedNames.has(word)),
    )
  )
    throw new Failure({
      code: "PERMISSION_DENIED",
      message:
        "This SQL or a parameter names a restricted column. Agents never hear about those, so it was not sent.",
    });
}

/** Refuses a question about something that may not go to an agent, before it is asked. */
export function checkSubject(state: MemoryState, connection: Connection, about: Subject): void {
  switch (about.kind) {
    case "statement":
      if (about.sql.trim() === "") throw invalid("There is no SQL to ask about.");
      maySend(about.sql, about.params, about.problem ?? "");
      return;
    case "table":
      // A closed connection still knows its tables. Only an unknown one would be looked up.
      if (!findTable(state, about.table) && connection.status.kind !== "connected")
        throw new Failure(disconnected(connection));
      tableOf(state, about.table);
      return;
    case "change": {
      const { target, proposedSql, title, intent } = changeOf(state, about.proposalId);
      if (target.connectionId !== connection.id)
        throw invalid("That change is for another connection.");
      maySend(proposedSql, [], title, intent);
      return;
    }
    case "areas": {
      const { areasMax } = defaults.limits.areaNames;
      if (about.areas.length === 0 || about.areas.length > areasMax)
        throw invalid(`Ask about 1 to ${areasMax} areas at once.`);
      if (about.areas.some((tables) => tables.length === 0))
        throw invalid("An area has at least one table.");
      if (areasHeld(state, about.areas).length === 0) throw notFound("table");
    }
  }
}

/** The areas without the tables that are gone. The window can show an index that is older. */
const areasHeld = (state: MemoryState, areas: readonly TableRef[][]): TableRef[][] =>
  areas
    .map((tables) => tables.filter((table) => findTable(state, table)))
    .filter((tables) => tables.length > 0);

const findTable = (state: MemoryState, ref: TableRef) =>
  (state.tables ?? lumenTables()).find(
    (t) => t.name === ref.name && (ref.schema === "" || t.schema === ref.schema),
  );

function tableOf(state: MemoryState, ref: TableRef) {
  const found = findTable(state, ref);
  if (!found) throw notFound("table");
  return found;
}

function changeOf(state: MemoryState, id: string) {
  const found = state.proposals.find((p) => p.id === id);
  if (!found) throw notFound("proposal");
  return found;
}

const say = (text: string): ScenarioStep => ({ kind: "say", text });

const access = (reason: string, actions: GrantAction[], tables: TableRef[]): ScenarioStep => ({
  kind: "requireAccess",
  reason,
  actions,
  tables,
  refusedText: "I cannot read {connection} without access. Allow it, or ask me to use Local.",
});

/** What the agent does with a question about the one thing in front of the person. */
export function stepsAbout(state: MemoryState, about: Subject): ScenarioStep[] {
  switch (about.kind) {
    case "statement":
      return about.problem === null ? explain(about.sql) : repair(about);
    case "table":
      return describe(tableOf(state, about.table));
    case "change": {
      const { proposedSql, state: now } = changeOf(state, about.proposalId);
      const rows = now.kind === "previewed" ? now.plan.rows.length : null;
      return [
        say(
          rows === null
            ? "It has no preview yet. The review shows which rows it is about.\n\n"
            : `Its preview has ${rows} ${rows === 1 ? "row" : "rows"}. Check that these are the rows you mean, and that the new values are right.\n\n`,
        ),
        ...(/\bwhere\b/i.test(proposedSql)
          ? []
          : [say("It has no `WHERE`, so it is about every row of the table.\n\n")]),
        say("I read only the statement. The decision is yours."),
      ];
    }
    case "areas":
      return nameAreas(areasHeld(state, about.areas));
  }
}

/** Makes a name of the table each area is known by: `order_items` becomes "Order items". */
function nameAreas(areas: readonly TableRef[][]): ScenarioStep[] {
  const names = areas.flatMap(([table]) => {
    if (!table) return [];
    const words = table.name.replaceAll("_", " ").trim();
    return [{ table, name: words.charAt(0).toUpperCase() + words.slice(1) }];
  });
  const count = names.length;
  return [
    {
      kind: "areaNames",
      call: {
        tool: "suggest_area_names",
        summary: `Suggested ${count} ${count === 1 ? "name" : "names"}`,
        detail: "",
      },
      names,
    },
    say(
      `I suggested names for ${count} ${count === 1 ? "area" : "areas"}, from the names of the tables. You decide whether to use them.`,
    ),
  ];
}

function explain(sql: string): ScenarioStep[] {
  const call: ToolSpec = { tool: "explain_query", summary: "Read the plan", detail: sql };
  return [
    access("To read how the database runs this statement.", ["readMetadata"], []),
    { kind: "tool", call },
    say("The database goes through all rows of the table, then sorts them.\n\n"),
    say("An index on the columns in `WHERE` can help. I did not run the statement."),
  ];
}

function describe(table: ReturnType<typeof lumenTables>[number]): ScenarioStep[] {
  const name = `${table.schema}.${table.name}`;
  const key = table.columns
    .filter((c) => c.primaryKeyPosition !== null)
    .map((c) => `\`${c.name}\``);
  const others = table.foreignKeys.map(
    (k) => `\`${k.columns.join(", ")}\` points at ${k.referencedTable}.`,
  );
  return [
    access(
      "To read how this table is defined.",
      ["readMetadata"],
      [{ schema: table.schema, name: table.name }],
    ),
    { kind: "tool", call: { tool: "describe_table", summary: "Read 1 table", detail: name } },
    say(
      `${table.name} has ${table.columns.length} columns. ${key.length > 0 ? `Its key is ${key.join(" and ")}.` : "It has no key."}\n\n`,
    ),
    say(others.length > 0 ? others.join(" ") : "It points at no other table."),
  ];
}

/** Puts right the name of the table the statement reads. */
function repair({ sql, params }: Extract<Subject, { kind: "statement" }>): ScenarioStep[] {
  const names = lumenTables().map((t) => t.name);
  const from = /\bfrom\s+(?:"?core"?\.)?"?(\w+)/i.exec(sql)?.[1];
  const to = from && names.find((name) => name !== from && oneLetterApart(from, name));
  if (!from || !to)
    return [
      say(
        "I know every name in this statement, or none that is close, so I cannot say what is wrong with it. I ran nothing.",
      ),
    ];
  const corrected = sql.replace(new RegExp(`\\b${from}\\b`, "g"), to);
  return [
    access(
      "To run the corrected query.",
      ["readMetadata", "runQuery"],
      [{ schema: "core", name: to }],
    ),
    {
      kind: "query",
      call: { tool: "run_read_query", summary: "Ran 1 query", detail: corrected },
      title: "Corrected query",
      sql: corrected,
      params,
    },
    say(`I changed \`${from}\` to \`${to}\`. The corrected query ran.`),
  ];
}

/** One letter added, dropped or replaced. */
function oneLetterApart(a: string, b: string): boolean {
  const [short, long] = a.length <= b.length ? [a, b] : [b, a];
  if (long.length - short.length > 1) return false;
  let at = 0;
  while (at < short.length && short[at] === long[at]) at += 1;
  return short.slice(short.length === long.length ? at + 1 : at) === long.slice(at + 1);
}

/** Reads `Set status to inactive where id is 3` for the rows of an attached tab. */
export function stepsToChange(
  state: MemoryState,
  connection: Connection,
  artifactId: string | undefined,
  text: string,
): ScenarioStep[] | null {
  const wish = /^set (\w+) to (.+) where (\w+) is (.+?)\.?$/im.exec(text.split("\n")[0] ?? "");
  if (!wish || !artifactId) return null;
  const [, column = "", value = "", by = "", is = ""] = wish;
  const version = state.artifactOf(artifactId).versions.findLast((v) => v.result !== null);
  const table = /\bfrom\s+(?:"?core"?\.)?"?(\w+)/i.exec(version?.sql ?? "")?.[1];
  const known = (name: string) => version?.result?.columns.find((c) => c.name === name);
  if (!table || !known(column) || !known(by))
    return [say("I do not know those columns in the attached tab. I drafted no change.")];
  const quoted = (name: string) => quoteIdentifier(connection.dialect, name);
  const literal = (name: string, given: string) =>
    known(name)?.type === "int" && /^-?\d+$/.test(given)
      ? given
      : `'${given.replaceAll("'", "''")}'`;
  return [
    access(
      "To draft this change.",
      ["readMetadata", "runQuery"],
      [{ schema: "core", name: table }],
    ),
    // An agent finds the rows before it writes the change.
    {
      kind: "query",
      call: { tool: "run_read_query", summary: "Ran 1 query", detail: table },
      title: "Rows to change",
      sql: version?.sql ?? "",
    },
    {
      kind: "propose",
      call: { tool: "propose_change", summary: "Drafted 1 change", detail: table },
      title: `Set ${column} to ${value} in 1 row`,
      intent: `Set ${column} to ${value}, as asked.`,
      sql: `UPDATE ${quoted(table)} SET ${quoted(column)} = ${literal(column, value)} WHERE ${quoted(by)} = ${literal(by, is)}`,
    },
    say(
      "I drafted a change of 1 row. Nothing has changed. Check the old and new values, then decide.",
    ),
  ];
}
