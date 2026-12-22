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
});
