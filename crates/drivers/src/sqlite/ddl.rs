//! Pulls comments out of the DDL SQLite keeps in `sqlite_schema.sql`.
//!
//! SQLite stores the statement from `CREATE` to the closing parenthesis, so only comments inside the
//! statement survive. Rules: a comment before the first column (after the opening parenthesis, or
//! between the name and the parenthesis) describes the table; a comment after code on the same line
//! describes that column; a comment on its own line describes the next column. Comments are text
//! from the database and stay untrusted.

use std::collections::HashMap;

const MAX_COMMENT_CHARS: usize = 2_000;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct DdlComments {
    pub table: Option<String>,
    /// Keyed by lowercase column name.
    pub columns: HashMap<String, String>,
}

#[derive(Debug)]
enum Token {
    Word(String),
    Quoted(String),
    Punct(char),
    Comment(String),
}

fn tokenize(sql: &str) -> Vec<(Token, usize)> {
    let chars: Vec<(usize, char)> = sql.char_indices().collect();
    let mut tokens = Vec::new();
    let mut line = 0;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i].1;
        let next = chars.get(i + 1).map(|p| p.1);
        match c {
            '\n' => {
                line += 1;
                i += 1;
            }
            c if c.is_whitespace() => i += 1,
            '-' if next == Some('-') => {
                let mut text = String::new();
                i += 2;
                while i < chars.len() && chars[i].1 != '\n' {
                    text.push(chars[i].1);
                    i += 1;
                }
                tokens.push((Token::Comment(text), line));
            }
            '/' if next == Some('*') => {
                let start_line = line;
                let mut text = String::new();
                i += 2;
                while i < chars.len()
                    && !(chars[i].1 == '*' && chars.get(i + 1).map(|p| p.1) == Some('/'))
                {
                    if chars[i].1 == '\n' {
                        line += 1;
                    }
                    text.push(chars[i].1);
                    i += 1;
                }
                i += 2;
                tokens.push((Token::Comment(text), start_line));
            }
            '\'' | '"' | '`' | '[' => {
                let close = if c == '[' { ']' } else { c };
                let mut text = String::new();
                i += 1;
                while i < chars.len() {
                    let ch = chars[i].1;
                    if ch == '\n' {
                        line += 1;
                    }
                    if ch == close {
                        if close != ']' && chars.get(i + 1).map(|p| p.1) == Some(close) {
                            text.push(close);
                            i += 2;
                            continue;
                        }
                        i += 1;
                        break;
                    }
                    text.push(ch);
                    i += 1;
                }
                tokens.push((Token::Quoted(text), line));
            }
            c if c.is_alphanumeric() || c == '_' || c == '$' => {
                let mut text = String::new();
                while i < chars.len()
                    && (chars[i].1.is_alphanumeric() || chars[i].1 == '_' || chars[i].1 == '$')
                {
                    text.push(chars[i].1);
                    i += 1;
                }
                tokens.push((Token::Word(text), line));
            }
            other => {
                tokens.push((Token::Punct(other), line));
                i += 1;
            }
        }
    }
    tokens
}

fn clean(text: &str) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    joined.chars().take(MAX_COMMENT_CHARS).collect()
}

fn join(parts: &[String]) -> Option<String> {
    let parts: Vec<&str> = parts
        .iter()
        .map(String::as_str)
        .filter(|p| !p.is_empty())
        .collect();
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" ").chars().take(MAX_COMMENT_CHARS).collect())
    }
}

pub(crate) fn extract(sql: &str, is_view: bool) -> DdlComments {
    let tokens = tokenize(sql);
    if is_view {
        let mut found = Vec::new();
        for (token, _) in &tokens {
            match token {
                Token::Word(w) if w.eq_ignore_ascii_case("as") => break,
                Token::Comment(text) => found.push(clean(text)),
                _ => {}
            }
        }
        return DdlComments {
            table: join(&found),
            columns: HashMap::new(),
        };
    }

    let mut table: Vec<String> = Vec::new();
    let mut per_column: HashMap<String, Vec<String>> = HashMap::new();
    // Item names by index; `None` for table constraints.
    let mut items: Vec<Option<String>> = Vec::new();
    let mut depth = 0_usize;
    let mut awaiting_name = false;
    let mut any_item_started = false;
    let mut last_code: Option<(usize, usize)> = None; // (line, item)
    let mut pending: Vec<String> = Vec::new();

    let attach = |items: &[Option<String>],
                  per_column: &mut HashMap<String, Vec<String>>,
                  index: usize,
                  text: String| {
        if let Some(Some(name)) = items.get(index) {
            per_column
                .entry(name.to_lowercase())
                .or_default()
                .push(text);
        }
    };

    for (token, line) in tokens {
        match token {
            Token::Comment(text) => {
                let text = clean(&text);
                if depth == 0 || !any_item_started {
                    table.push(text);
                } else if let Some((_, item)) = last_code.filter(|(l, _)| *l == line) {
                    attach(&items, &mut per_column, item, text);
                } else {
                    pending.push(text);
                }
            }
            Token::Punct('(') => {
                depth += 1;
                if depth == 1 {
                    awaiting_name = true;
                } else if let Some(item) = items.len().checked_sub(1) {
                    last_code = Some((line, item));
                }
            }
            Token::Punct(')') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
            }
            Token::Punct(',') if depth == 1 => awaiting_name = true,
            Token::Word(text) | Token::Quoted(text) if depth >= 1 && awaiting_name => {
                awaiting_name = false;
                let constraint = ["constraint", "primary", "unique", "check", "foreign"]
                    .iter()
                    .any(|k| text.eq_ignore_ascii_case(k));
                items.push(if constraint { None } else { Some(text) });
                let index = items.len() - 1;
                if any_item_started {
                    for text in pending.drain(..) {
                        attach(&items, &mut per_column, index, text);
                    }
                } else {
                    table.append(&mut pending);
                }
                any_item_started = true;
                last_code = Some((line, index));
            }
            _ => {
                if let Some(item) = items.len().checked_sub(1).filter(|_| depth >= 1) {
                    last_code = Some((line, item));
                }
            }
        }
    }

    DdlComments {
        table: join(&table),
        columns: per_column
            .into_iter()
            .filter_map(|(name, parts)| join(&parts).map(|text| (name, text)))
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn table_and_column_comments() {
        let sql = "CREATE TABLE accounts ( -- Who signed up.\n  id INTEGER PRIMARY KEY,\n  email TEXT NOT NULL, -- Login address.\n  -- Two-letter code, kept apart.\n  country TEXT,\n  note TEXT /* free text */\n)";
        let found = extract(sql, false);
        assert_eq!(found.table.as_deref(), Some("Who signed up."));
        assert_eq!(
            found.columns.get("email").map(String::as_str),
            Some("Login address.")
        );
        assert_eq!(
            found.columns.get("country").map(String::as_str),
            Some("Two-letter code, kept apart.")
        );
        assert_eq!(
            found.columns.get("note").map(String::as_str),
            Some("free text")
        );
        assert!(!found.columns.contains_key("id"));
    }

    #[test]
    fn leading_own_line_comment_is_the_table_comment() {
        let sql = "CREATE TABLE t (\n  -- Table note.\n  a INT, -- col a\n  PRIMARY KEY (a)\n)";
        let found = extract(sql, false);
        assert_eq!(found.table.as_deref(), Some("Table note."));
        assert_eq!(found.columns.get("a").map(String::as_str), Some("col a"));
    }

    #[test]
    fn comment_before_the_parenthesis() {
        let found = extract("CREATE TABLE t /* about t */ (a INT)", false);
        assert_eq!(found.table.as_deref(), Some("about t"));
    }

    #[test]
    fn commas_and_comment_markers_inside_quotes_are_not_structure() {
        let sql = "CREATE TABLE t (\n  a TEXT DEFAULT 'x,-- not a comment', -- real\n  \"b, c\" INT CHECK (b IN (1,2)) -- second\n)";
        let found = extract(sql, false);
        assert_eq!(found.columns.get("a").map(String::as_str), Some("real"));
        assert_eq!(
            found.columns.get("b, c").map(String::as_str),
            Some("second")
        );
        assert_eq!(found.table, None);
    }

    #[test]
    fn views_use_comments_before_as() {
        let found = extract(
            "CREATE VIEW v /* tidy accounts */ AS SELECT 1 -- later",
            true,
        );
        assert_eq!(found.table.as_deref(), Some("tidy accounts"));
    }

    #[test]
    fn no_comments_gives_nothing() {
        assert_eq!(
            extract("CREATE TABLE t (a INT)", false),
            DdlComments::default()
        );
    }

    #[test]
    fn long_comments_are_capped() {
        let sql = format!("CREATE TABLE t ( -- {}\n a INT)", "x".repeat(5_000));
        let found = extract(&sql, false);
        assert_eq!(
            found.table.map(|t| t.chars().count()),
            Some(MAX_COMMENT_CHARS)
        );
    }
}
