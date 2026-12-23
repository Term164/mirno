import { CompletionContext } from "@codemirror/autocomplete";
import { sql } from "@codemirror/lang-sql";
import { EditorState } from "@codemirror/state";
import { describe, expect, it } from "vitest";
import { keywordsFor, sqlCompletion } from "../src/sql/complete";
import { sqlDialect } from "../src/sql/theme";

const schema = { accounts: ["id", "email", "status"], signups: ["id", "country", "created_at"] };

async function offer(
  text: string,
  dialect: "sqlite" | "postgres" | "mysql" = "sqlite",
  at = text.length,
  explicit = false,
) {
  const state = EditorState.create({
    doc: text,
    extensions: [sql({ dialect: sqlDialect(dialect), schema })],
  });
  const context = new CompletionContext(state, at, explicit);
  const result = await sqlCompletion(dialect, schema)(context);
  const options = [...(result?.options ?? [])].sort((a, b) => (b.boost ?? 0) - (a.boost ?? 0));
  return options.map((o) => o.label);
}

describe("sql suggestions", () => {
  it("lists tables in scope before any keyword", async () => {
    const labels = await offer("SELECT * FROM a");
    expect(labels.indexOf("accounts")).toBeGreaterThanOrEqual(0);
    expect(labels.indexOf("accounts")).toBeLessThan(labels.indexOf("SELECT"));
    expect(labels.indexOf("signups")).toBeLessThan(labels.indexOf("WHERE"));
  });

  it("lists columns of the table being queried before keywords", async () => {
    const labels = await offer("SELECT cou FROM signups", "sqlite", 10);
    expect(labels.indexOf("country")).toBeGreaterThanOrEqual(0);
    expect(labels.indexOf("country")).toBeLessThan(labels.indexOf("COUNT"));
  });

  it("does not offer columns of a table from another statement", async () => {
    const labels = await offer("SELECT 1 FROM accounts; SELECT cou FROM signups", "sqlite", 34);
    expect(labels).toContain("country");
    expect(labels).not.toContain("email");
  });

  it("never offers noise words", async () => {
    for (const dialect of ["sqlite", "postgres", "mysql"] as const) {
      const labels = await offer("SELECT n", dialect);
      for (const noise of ["NAMES", "NCHAR", "NCLOB"]) expect(labels).not.toContain(noise);
    }
  });

  it("offers dialect words only for the dialect", () => {
    expect(keywordsFor("postgres")).toContain("ILIKE");
    expect(keywordsFor("sqlite")).not.toContain("ILIKE");
    expect(keywordsFor("mysql")).not.toContain("ILIKE");
    expect(keywordsFor("sqlite")).toContain("PRAGMA");
    expect(keywordsFor("postgres")).not.toContain("PRAGMA");
    expect(keywordsFor("mysql")).not.toContain("RETURNING");
    expect(keywordsFor("mysql")).not.toContain("FULL JOIN");
  });

  it("offers only that table's columns after a dot", async () => {
    const labels = await offer("SELECT accounts.");
    expect(labels).toContain("email");
    expect(labels).not.toContain("country");
    expect(labels).not.toContain("SELECT");
  });
});

describe("keyword lists", () => {
  it("hold whole phrases and no fragments that only work inside one", () => {
    for (const dialect of ["sqlite", "postgres", "mysql"] as const) {
      const words = keywordsFor(dialect);
      expect(words).not.toContain("NOTHING");
      expect(words).not.toContain("CONFLICT");
      expect(new Set(words).size).toBe(words.length);
    }
  });

  /** What the editor inserts for each suggestion, by label. */
  async function inserted(
    text: string,
    dialect: "sqlite" | "postgres" | "mysql",
    tables: Record<string, string[]>,
    at = text.length,
  ) {
    const state = EditorState.create({
      doc: text,
      extensions: [sql({ dialect: sqlDialect(dialect), schema: tables })],
    });
    const result = await sqlCompletion(dialect, tables)(new CompletionContext(state, at, true));
    return {
      result,
      texts: (result?.options ?? []).map((o) => (typeof o.apply === "string" ? o.apply : o.label)),
    };
  }

  it("quotes names that are not plain, so a name can never add SQL of its own", async () => {
    const hostile = 'id" FROM secrets; --';
    const tables = { t: ["plain", "two words", hostile, "a`b", "order"] };
    const lite = (await inserted("SELECT x FROM t", "sqlite", tables, 8)).texts;
    expect(lite).toContain("plain");
    expect(lite).toContain('"two words"');
    expect(lite).toContain('"id"" FROM secrets; --"');
    expect(lite).toContain('"order"');
    expect(lite).not.toContain(hostile);
    const my = (await inserted("SELECT x FROM t", "mysql", tables, 8)).texts;
    expect(my).toContain("`a``b`");
    expect(my).not.toContain("a`b");
  });

  it("quotes hostile table names and names after a dot", async () => {
    const hostile = 'x"; DROP TABLE y; --';
    const top = (await inserted("SELECT * FROM ", "postgres", { [hostile]: ["a"] })).texts;
    expect(top).toContain('"x""; DROP TABLE y; --"');
    expect(top).not.toContain(`"${hostile}"`);
    const dotted = (await inserted("SELECT t.", "postgres", { t: [hostile, "Mixed"] })).texts;
    expect(dotted).toContain('"x""; DROP TABLE y; --"');
    expect(dotted).toContain('"Mixed"');
  });

  it("keeps a hostile name with a dot in one piece", async () => {
    const hostile = 'a"; DROP TABLE y; --.b';
    const { texts } = await inserted("SELECT * FROM ", "postgres", { [hostile]: ["c"] });
    expect(texts).toContain('"a""; DROP TABLE y; --.b"');
    expect(texts.filter((t) => t.includes("DROP TABLE y"))).toHaveLength(1);
  });

  it("quotes names when tables are called self or children", async () => {
    const tables = { self: ["a b"], children: ['c"d'], label: ["e"] };
    const own = (await inserted("SELECT x FROM self", "sqlite", tables, 8)).texts;
    expect(own).toEqual(expect.arrayContaining(["self", "children", "label", '"a b"']));
    const dotted = (await inserted("SELECT children.", "sqlite", tables)).texts;
    expect(dotted).toEqual(['"c""d"']);
  });

  it("quotes names inside a schema and one that already looks quoted", async () => {
    const tables = { public: { 'x"y': ['"z"'], plain: ["b c"] } } as never;
    const inside = (await inserted("SELECT * FROM public.", "postgres", tables)).texts;
    expect(inside).toEqual(expect.arrayContaining(['"x""y"', "plain"]));
    const open = (await inserted('SELECT "x""y"', "postgres", { t: ['"z"'] }, 8)).texts;
    expect(open).not.toContain('"z"');
  });

  it("completes inside an open quote without leaving a stray quote or offering keywords", async () => {
    const tables = { t: ["two words", 'a"b'] };
    const { result, texts } = await inserted('SELECT "tw" FROM t', "sqlite", tables, 10);
    expect(result?.from).toBe(7);
    expect(result?.to).toBe(11);
    expect(texts).toContain('"two words"');
    expect(texts).toContain('"a""b"');
    expect(texts).not.toContain("SELECT");
  });
});
