import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import type { Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { highlightCode, tagHighlighter, tags as t, type Tag } from "@lezer/highlight";
import { MySQL, PostgreSQL, SQLite, sql, type SQLDialect } from "@codemirror/lang-sql";
import { unknownKind, type Dialect } from "@mirno/contracts";
import { measuresLetters } from "./measure";

export function sqlDialect(dialect: Dialect): SQLDialect {
  switch (dialect) {
    case "postgres":
      return PostgreSQL;
    case "mysql":
      return MySQL;
    case "sqlite":
      return SQLite;
    default:
      return unknownKind(dialect, SQLite, "dialect");
  }
}

export function dialectLabel(dialect: Dialect): string {
  switch (dialect) {
    case "postgres":
      return "PostgreSQL";
    case "mysql":
      return "MySQL";
    case "sqlite":
      return "SQLite";
    default:
      return unknownKind(dialect, "SQL", "dialect");
  }
}

interface TokenStyle {
  tag: Tag[];
  color: string;
  fontWeight?: string;
  fontStyle?: string;
}

/**
 * The colours of SQL are tokens of their own. Mirno's themes leave them at the semantic colour
 * each one falls back to; another theme may set them. Weight and slant belong to Mirno.
 */
const TOKEN_STYLES: readonly TokenStyle[] = [
  {
    tag: [t.keyword, t.operatorKeyword, t.modifier],
    color: "var(--mirno-syntax-keyword)",
    fontWeight: "600",
  },
  { tag: [t.string, t.special(t.string)], color: "var(--mirno-syntax-string)" },
  { tag: [t.number, t.bool, t.null], color: "var(--mirno-syntax-number)" },
  {
    tag: [t.lineComment, t.blockComment],
    color: "var(--mirno-syntax-comment)",
    fontStyle: "italic",
  },
  { tag: [t.typeName, t.standard(t.name)], color: "var(--mirno-syntax-type)", fontWeight: "600" },
  { tag: [t.operator], color: "var(--mirno-syntax-operator)" },
  { tag: [t.punctuation, t.separator], color: "var(--mirno-muted)" },
];

const highlight = HighlightStyle.define([...TOKEN_STYLES]);

/** Names each token by its place in the list, for SQL that is drawn without an editor. */
const byPlace = tagHighlighter(
  TOKEN_STYLES.flatMap(({ tag }, place) => tag.map((one) => ({ tag: one, class: `${place}` }))),
);

export interface SqlToken {
  text: string;
  /** Null for what has no colour of its own, such as a name. */
  style: TokenStyle | null;
}

/**
 * SQL on one line, with the colours the editor gives it. It is read with its line breaks and joined
 * afterwards, because a comment ends where its line does.
 */
export function sqlOnOneLine(text: string, dialect: Dialect | null): SqlToken[] {
  if (dialect === null) return [{ text: text.replace(/\s+/g, " ").trim(), style: null }];
  const tokens: SqlToken[] = [];
  const add = (part: string, style: TokenStyle | null) => {
    const last = tokens.at(-1);
    const spaced = part.replace(/\s+/g, " ");
    const joined = !last || last.text.endsWith(" ") ? spaced.trimStart() : spaced;
    if (joined !== "") tokens.push({ text: joined, style });
  };
  highlightCode(
    text,
    sqlDialect(dialect).language.parser.parse(text),
    byPlace,
    (part, classes) => add(part, TOKEN_STYLES[Number(classes.split(" ")[0] || Number.NaN)] ?? null),
    () => add(" ", null),
  );
  const last = tokens.at(-1);
  if (last) last.text = last.text.trimEnd();
  return tokens;
}

const chrome: Extension = EditorView.theme({
  "&": {
    color: "var(--mirno-ink)",
    backgroundColor: "transparent",
    fontFamily: "var(--mirno-font-mono)",
    fontSize: "var(--mirno-text-code)",
  },
  ".cm-scroller": { fontFamily: "var(--mirno-font-mono)", lineHeight: "var(--mirno-leading-code)" },
  ".cm-content": { caretColor: "var(--mirno-ink)", padding: "4px 0" },
  ".cm-line": { padding: "0 12px 0 8px" },
  // The hint in an empty editor is text to read, so it takes the colour that every theme checks.
  ".cm-placeholder": { color: "var(--mirno-muted)" },
  // The gutter stays in place while a long line scrolls sideways, so it needs a solid ground.
  ".cm-gutters": {
    backgroundColor: "var(--mirno-surface)",
    color: "var(--mirno-muted)",
    border: "none",
    borderRight: "1px solid var(--mirno-rule)",
    paddingLeft: "8px",
    zIndex: "2",
  },
  ".cm-activeLine": { backgroundColor: "var(--mirno-hover)" },
  ".cm-activeLineGutter": { backgroundColor: "transparent", color: "var(--mirno-ink)" },
  "&.cm-focused": { outline: "none" },
  // Drawn above the content, because the gutter's solid ground would cover part of an outline.
  "&.cm-focused::after": {
    content: '""',
    position: "absolute",
    inset: "0",
    zIndex: "300",
    border: "var(--mirno-ring) solid var(--mirno-focus)",
    pointerEvents: "none",
  },
  ".cm-selectionBackground, &.cm-focused > .cm-scroller > .cm-selectionLayer .cm-selectionBackground":
    {
      backgroundColor: "var(--mirno-selected)",
    },
  "&.cm-focused .cm-cursor": { borderLeftColor: "var(--mirno-ink)" },
  ".cm-tooltip": {
    backgroundColor: "var(--mirno-surface)",
    color: "var(--mirno-ink)",
    border: "1px solid var(--mirno-rule)",
    borderRadius: "var(--mirno-radius-panel)",
    boxShadow: "var(--mirno-shadow-float)",
    fontFamily: "var(--mirno-font-sans)",
    fontSize: "var(--mirno-text-ui)",
  },
  ".cm-tooltip-autocomplete > ul > li": { padding: "2px 8px", lineHeight: "20px" },
  ".cm-tooltip-autocomplete > ul > li[aria-selected]": {
    backgroundColor: "var(--mirno-selected)",
    color: "var(--mirno-ink)",
  },
  ".cm-completionDetail": { color: "var(--mirno-muted)", fontStyle: "normal", marginLeft: "8px" },
  ".cm-completionMatchedText": {
    textDecoration: "none",
    fontWeight: "700",
    color: "var(--mirno-accent)",
  },
});

/** Editor chrome shared by the read-only view and the desktop editor. */
export const mirnoEditorTheme: Extension = [chrome, measuresLetters];

export const mirnoHighlighting: Extension = syntaxHighlighting(highlight);

export function sqlLanguage(
  dialect: Dialect,
  schema?: Record<string, readonly string[]>,
): Extension {
  return schema
    ? sql({ dialect: sqlDialect(dialect), schema, upperCaseKeywords: true })
    : sql({ dialect: sqlDialect(dialect) });
}
