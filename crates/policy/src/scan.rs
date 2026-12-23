//! A lexical pass over raw bytes that finds statement boundaries.
//!
//! It knows strings, quoted identifiers, comments and dollar quoting for each dialect, and it
//! never fails: unfinished text simply runs to the end of the input. Byte offsets it returns are
//! always on UTF-8 character boundaries because every delimiter it reacts to is ASCII.

use mirno_contracts::Dialect;

/// Lexical rules that differ between engines.
#[derive(Clone, Copy)]
struct Rules {
    nested_comments: bool,
    hash_comment: bool,
    dash_comment_needs_space: bool,
    /// `\` escapes inside every quoted string.
    backslash_strings: bool,
    /// `"..."` is a string rather than an identifier.
    double_quote_is_string: bool,
    /// `E'...'` strings use `\` escapes.
    e_strings: bool,
    dollar_quotes: bool,
    backtick_identifiers: bool,
    bracket_identifiers: bool,
    /// `/*! ... */` and `/*+ ... */` are executed by the server.
    executable_comments: bool,
}

fn rules(dialect: Dialect) -> Rules {
    match dialect {
        Dialect::Sqlite => Rules {
            nested_comments: false,
            hash_comment: false,
            dash_comment_needs_space: false,
            backslash_strings: false,
            double_quote_is_string: false,
            e_strings: false,
            dollar_quotes: false,
            backtick_identifiers: true,
            bracket_identifiers: true,
            executable_comments: false,
        },
        Dialect::Postgres => Rules {
            nested_comments: true,
            hash_comment: false,
            dash_comment_needs_space: false,
            backslash_strings: false,
            double_quote_is_string: false,
            e_strings: true,
            dollar_quotes: true,
            backtick_identifiers: false,
            bracket_identifiers: false,
            executable_comments: false,
        },
        Dialect::Mysql => Rules {
            nested_comments: false,
            hash_comment: true,
            dash_comment_needs_space: true,
            backslash_strings: true,
            double_quote_is_string: true,
            e_strings: false,
            dollar_quotes: false,
            backtick_identifiers: true,
            bracket_identifiers: false,
            executable_comments: true,
        },
    }
}

/// One statement found in a script.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Segment {
    /// Text after the previous separator up to this one, comments included.
    pub raw_start: usize,
    pub raw_end: usize,
    /// First and one past the last significant byte: no surrounding space or comments.
    pub start: usize,
    pub end: usize,
}

pub(crate) struct Scan {
    pub segments: Vec<Segment>,
    /// A comment the server would execute was found outside strings and identifiers.
    pub executable_comment: bool,
    /// Text whose meaning depends on server settings or on engine-only syntax, so that the
    /// parser and the server may read it differently.
    pub lexer_difference: Option<&'static str>,
}

fn is_ident_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80
}

fn skip_quoted(bytes: &[u8], open: usize, backslash: bool) -> usize {
    let quote = bytes[open];
    let mut at = open + 1;
    while at < bytes.len() {
        let byte = bytes[at];
        if backslash && byte == b'\\' {
            at += 2;
        } else if byte == quote {
            if bytes.get(at + 1) == Some(&quote) {
                at += 2;
            } else {
                return at + 1;
            }
        } else {
            at += 1;
        }
    }
    bytes.len()
}

/// PostgreSQL ends a `--` comment at a carriage return, while the parser reads to the line feed.
/// A bare carriage return inside the comment therefore hides text from one of them.
fn cr_ends_comment(comment: &[u8]) -> bool {
    comment
        .iter()
        .enumerate()
        .any(|(i, &b)| b == b'\r' && comment.get(i + 1).is_some_and(|&n| n != b'\n'))
}

fn skip_line(bytes: &[u8], from: usize) -> usize {
    bytes[from..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(bytes.len(), |p| from + p)
}

fn skip_block_comment(bytes: &[u8], open: usize, nested: bool) -> usize {
    let mut depth = 1usize;
    let mut at = open + 2;
    while at < bytes.len() {
        if bytes[at] == b'*' && bytes.get(at + 1) == Some(&b'/') {
            depth -= 1;
            at += 2;
            if depth == 0 {
                return at;
            }
        } else if nested && bytes[at] == b'/' && bytes.get(at + 1) == Some(&b'*') {
            depth += 1;
            at += 2;
        } else {
            at += 1;
        }
    }
    bytes.len()
}

/// Returns the end of a dollar-quoted string starting at `open`, or `None` when it is not one.
fn skip_dollar_quote(bytes: &[u8], open: usize) -> Option<usize> {
    if open > 0 && is_ident_byte(bytes[open - 1]) {
        return None;
    }
    let mut at = open + 1;
    while at < bytes.len()
        && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_' || bytes[at] >= 0x80)
    {
        at += 1;
    }
    if bytes.get(at) != Some(&b'$') || bytes.get(open + 1).is_some_and(u8::is_ascii_digit) {
        return None;
    }
    let tag = &bytes[open..=at];
    let body = at + 1;
    let found = bytes[body..].windows(tag.len()).position(|w| w == tag);
    Some(found.map_or(bytes.len(), |p| body + p + tag.len()))
}

/// `U&'...'` and `U&"..."`: PostgreSQL decodes escapes inside, so the real name or text differs.
fn is_unicode_escape(bytes: &[u8], quote: usize) -> bool {
    quote >= 2
        && bytes[quote - 1] == b'&'
        && matches!(bytes[quote - 2], b'u' | b'U')
        && (quote < 3 || !is_ident_byte(bytes[quote - 3]))
}

pub(crate) fn scan(dialect: Dialect, sql: &str) -> Scan {
    let rules = rules(dialect);
    let bytes = sql.as_bytes();
    let n = bytes.len();
    let mut segments = Vec::new();
    let mut executable_comment = false;
    let mut lexer_difference: Option<&'static str> = None;
    let mut raw_start = 0usize;
    let mut first: Option<usize> = None;
    let mut last = 0usize;
    let mut at = 0usize;

    macro_rules! significant {
        ($from:expr, $to:expr) => {{
            if first.is_none() {
                first = Some($from);
            }
            last = $to;
        }};
    }

    while at < n {
        let byte = bytes[at];
        let next = bytes.get(at + 1).copied();
        match byte {
            b';' => {
                if let Some(start) = first.take() {
                    segments.push(Segment {
                        raw_start,
                        raw_end: at,
                        start,
                        end: last,
                    });
                }
                at += 1;
                raw_start = at;
            }
            b' ' | b'\t' | b'\n' | b'\r' | 0x0c => at += 1,
            b'-' if next == Some(b'-')
                && (!rules.dash_comment_needs_space
                    || bytes
                        .get(at + 2)
                        .is_none_or(|b| b.is_ascii_whitespace() || b.is_ascii_control())) =>
            {
                let from = at;
                at = skip_line(bytes, at + 2);
                if dialect == Dialect::Postgres && cr_ends_comment(&bytes[from..at]) {
                    lexer_difference.get_or_insert("a carriage return inside a comment");
                }
            }
            b'#' if rules.hash_comment => at = skip_line(bytes, at + 1),
            b'/' if next == Some(b'*') => {
                let end = skip_block_comment(bytes, at, rules.nested_comments);
                let marker = bytes.get(at + 2).copied();
                let executes = rules.executable_comments
                    && (marker == Some(b'!')
                        || marker == Some(b'+')
                        || (marker == Some(b'M') && bytes.get(at + 3) == Some(&b'!')));
                if executes {
                    executable_comment = true;
                    significant!(at, end);
                }
                at = end;
            }
            b'\'' | b'"' if dialect == Dialect::Postgres && is_unicode_escape(bytes, at) => {
                lexer_difference.get_or_insert("a Unicode escape (U&)");
                let end = skip_quoted(bytes, at, false);
                significant!(at, end);
                at = end;
            }
            b'\'' => {
                let e_string = rules.e_strings
                    && at > 0
                    && matches!(bytes[at - 1], b'e' | b'E')
                    && (at < 2 || !is_ident_byte(bytes[at - 2]));
                let end = skip_quoted(bytes, at, rules.backslash_strings || e_string);
                if dialect == Dialect::Mysql && bytes[at..end].contains(&b'\\') {
                    lexer_difference.get_or_insert("a backslash inside a string");
                }
                significant!(at, end);
                at = end;
            }
            b'"' => {
                if dialect == Dialect::Mysql {
                    lexer_difference.get_or_insert("double-quoted text");
                }
                let end = skip_quoted(
                    bytes,
                    at,
                    rules.double_quote_is_string && rules.backslash_strings,
                );
                significant!(at, end);
                at = end;
            }
            b'`' if rules.backtick_identifiers => {
                let end = skip_quoted(bytes, at, false);
                significant!(at, end);
                at = end;
            }
            b'[' if rules.bracket_identifiers => {
                let end = bytes[at + 1..]
                    .iter()
                    .position(|&b| b == b']')
                    .map_or(n, |p| at + 2 + p);
                significant!(at, end);
                at = end;
            }
            b'$' if rules.dollar_quotes => {
                if let Some(end) = skip_dollar_quote(bytes, at) {
                    significant!(at, end);
                    at = end;
                } else {
                    significant!(at, at + 1);
                    at += 1;
                }
            }
            0x00..=0x1f | 0x7f => {
                lexer_difference.get_or_insert("a control character");
                significant!(at, at + 1);
                at += 1;
            }
            0xef if bytes[at..].starts_with(&[0xef, 0xbb, 0xbf]) => {
                // SQLite reads a byte-order mark at the start of a token as a space.
                lexer_difference.get_or_insert("an invisible byte-order mark (U+FEFF)");
                significant!(at, at + 3);
                at += 3;
            }
            _ => {
                significant!(at, at + 1);
                at += 1;
            }
        }
    }
    if let Some(start) = first {
        segments.push(Segment {
            raw_start,
            raw_end: n,
            start,
            end: last,
        });
    }
    Scan {
        segments,
        executable_comment,
        lexer_difference,
    }
}
