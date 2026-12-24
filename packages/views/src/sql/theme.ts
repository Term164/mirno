import { HighlightStyle, syntaxHighlighting } from "@codemirror/language";
import type { Extension } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { tags as t } from "@lezer/highlight";
import { MySQL, PostgreSQL, SQLite, sql, type SQLDialect } from "@codemirror/lang-sql";
import { unknownKind, type Dialect } from "@mirno/contracts";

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

/**
 * The colours of SQL are tokens of their own. Mirno's themes leave them at the semantic colour
 * each one falls back to; another theme may set them. Weight and slant belong to Mirno.
 */
const highlight = HighlightStyle.define([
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
  { tag: t.operator, color: "var(--mirno-syntax-operator)" },
  { tag: [t.punctuation, t.separator], color: "var(--mirno-muted)" },
]);

/** Editor chrome shared by the read-only view and the desktop editor. */
export const mirnoEditorTheme: Extension = EditorView.theme({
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

export const mirnoHighlighting: Extension = syntaxHighlighting(highlight);

export function sqlLanguage(
  dialect: Dialect,
  schema?: Record<string, readonly string[]>,
): Extension {
  return schema
    ? sql({ dialect: sqlDialect(dialect), schema, upperCaseKeywords: true })
    : sql({ dialect: sqlDialect(dialect) });
}
