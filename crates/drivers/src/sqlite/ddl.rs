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

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

struct Lexer {
    chars: Vec<char>,
    at: usize,
    line: usize,
    tokens: Vec<(Token, usize)>,
}

impl Lexer {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).copied()
    }

    fn line_comment(&mut self) {
        self.at += 2;
        let mut text = String::new();
        while let Some(c) = self.peek(0).filter(|c| *c != '\n') {
            text.push(c);
            self.at += 1;
        }
        self.tokens.push((Token::Comment(text), self.line));
    }

    fn block_comment(&mut self) {
        let start_line = self.line;
        self.at += 2;
        let mut text = String::new();
        while let Some(c) = self.peek(0) {
            if c == '*' && self.peek(1) == Some('/') {
                break;
            }
            if c == '\n' {
                self.line += 1;
            }
            text.push(c);
            self.at += 1;
        }
        self.at += 2;
        self.tokens.push((Token::Comment(text), start_line));
    }

    /// A name or string in quotes. Square brackets do not double their closing mark.
    fn quoted(&mut self, open: char) {
        let close = if open == '[' { ']' } else { open };
        self.at += 1;
        let mut text = String::new();
        while let Some(c) = self.peek(0) {
            if c == '\n' {
                self.line += 1;
            }
            if c == close {
                if close != ']' && self.peek(1) == Some(close) {
                    text.push(close);
                    self.at += 2;
                    continue;
                }
                self.at += 1;
                break;
            }
            text.push(c);
            self.at += 1;
        }
        self.tokens.push((Token::Quoted(text), self.line));
    }

    fn word(&mut self) {
        let mut text = String::new();
        while let Some(c) = self.peek(0).filter(|c| is_word_char(*c)) {
            text.push(c);
            self.at += 1;
        }
        self.tokens.push((Token::Word(text), self.line));
    }

    fn run(mut self) -> Vec<(Token, usize)> {
        while let Some(c) = self.peek(0) {
            match c {
                '\n' => {
                    self.line += 1;
                    self.at += 1;
                }
                c if c.is_whitespace() => self.at += 1,
                '-' if self.peek(1) == Some('-') => self.line_comment(),
                '/' if self.peek(1) == Some('*') => self.block_comment(),
                '\'' | '"' | '`' | '[' => self.quoted(c),
                c if is_word_char(c) => self.word(),
                other => {
                    self.tokens.push((Token::Punct(other), self.line));
                    self.at += 1;
                }
            }
        }
        self.tokens
    }
}

fn tokenize(sql: &str) -> Vec<(Token, usize)> {
    Lexer {
        chars: sql.chars().collect(),
        at: 0,
        line: 0,
        tokens: Vec::new(),
    }
    .run()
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

/// Comments before the first `AS` describe a view. Later ones belong to the query.
fn view_comments(tokens: &[(Token, usize)]) -> DdlComments {
    let mut found = Vec::new();
    for (token, _) in tokens {
        match token {
            Token::Word(w) if w.eq_ignore_ascii_case("as") => break,
            Token::Comment(text) => found.push(clean(text)),
            _ => {}
        }
    }
    DdlComments {
        table: join(&found),
        columns: HashMap::new(),
    }
}

/// Walks the tokens of a `CREATE TABLE` and decides which item each comment belongs to.
#[derive(Default)]
struct TableReader {
    table: Vec<String>,
    per_column: HashMap<String, Vec<String>>,
    /// Item names by index; `None` for table constraints.
    items: Vec<Option<String>>,
    depth: usize,
    awaiting_name: bool,
    any_item_started: bool,
    /// `(line, item)` of the last code seen.
    last_code: Option<(usize, usize)>,
    pending: Vec<String>,
}

impl TableReader {
    fn attach(&mut self, index: usize, text: String) {
        if let Some(Some(name)) = self.items.get(index) {
            self.per_column
                .entry(name.to_lowercase())
                .or_default()
                .push(text);
        }
    }

    fn comment(&mut self, text: &str, line: usize) {
        let text = clean(text);
        if self.depth == 0 || !self.any_item_started {
            self.table.push(text);
        } else if let Some((_, item)) = self.last_code.filter(|(l, _)| *l == line) {
            self.attach(item, text);
        } else {
            self.pending.push(text);
        }
    }

    fn open_paren(&mut self, line: usize) {
        self.depth += 1;
        if self.depth == 1 {
            self.awaiting_name = true;
        } else if let Some(item) = self.items.len().checked_sub(1) {
            self.last_code = Some((line, item));
        }
    }

    fn item_name(&mut self, text: String, line: usize) {
        self.awaiting_name = false;
        let constraint = ["constraint", "primary", "unique", "check", "foreign"]
            .iter()
            .any(|k| text.eq_ignore_ascii_case(k));
        self.items.push(if constraint { None } else { Some(text) });
        let index = self.items.len() - 1;
        if self.any_item_started {
            for text in std::mem::take(&mut self.pending) {
                self.attach(index, text);
            }
        } else {
            self.table.append(&mut self.pending);
        }
        self.any_item_started = true;
        self.last_code = Some((line, index));
    }

    fn other_code(&mut self, line: usize) {
        if let Some(item) = self.items.len().checked_sub(1).filter(|_| self.depth >= 1) {
            self.last_code = Some((line, item));
        }
    }

    /// Returns false once the statement's closing parenthesis has been read.
    fn feed(&mut self, token: Token, line: usize) -> bool {
        match token {
            Token::Comment(text) => self.comment(&text, line),
            Token::Punct('(') => self.open_paren(line),
            Token::Punct(')') => {
                self.depth = self.depth.saturating_sub(1);
                if self.depth == 0 {
                    return false;
                }
            }
            Token::Punct(',') if self.depth == 1 => self.awaiting_name = true,
            Token::Word(text) | Token::Quoted(text) if self.depth >= 1 && self.awaiting_name => {
                self.item_name(text, line);
            }
            _ => self.other_code(line),
        }
        true
    }

    fn finish(self) -> DdlComments {
        DdlComments {
            table: join(&self.table),
            columns: self
                .per_column
                .into_iter()
                .filter_map(|(name, parts)| join(&parts).map(|text| (name, text)))
                .collect(),
        }
    }
}

pub(crate) fn extract(sql: &str, is_view: bool) -> DdlComments {
    let tokens = tokenize(sql);
    if is_view {
        return view_comments(&tokens);
    }
    let mut reader = TableReader::default();
    for (token, line) in tokens {
        if !reader.feed(token, line) {
            break;
        }
    }
    reader.finish()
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
