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
    let mut scanner = Scanner {
        bytes: sql.as_bytes(),
        dialect,
        rules: rules(dialect),
        at: 0,
        raw_start: 0,
        first: None,
        last: 0,
        found: Scan {
            segments: Vec::new(),
            executable_comment: false,
            lexer_difference: None,
        },
    };
    while scanner.at < scanner.bytes.len() {
        scanner.step();
    }
    scanner.end_statement();
    scanner.found
}

struct Scanner<'a> {
    bytes: &'a [u8],
    dialect: Dialect,
    rules: Rules,
    at: usize,
    /// Where the text of the current statement begins, comments included.
    raw_start: usize,
    /// The first significant byte of the current statement, once there is one.
    first: Option<usize>,
    last: usize,
    found: Scan,
}

impl Scanner<'_> {
    /// Moves over one token, or over one byte of a word.
    fn step(&mut self) {
        let next = self.peek(1);
        match self.bytes[self.at] {
            b';' => {
                self.end_statement();
                self.at += 1;
                self.raw_start = self.at;
            }
            b' ' | b'\t' | b'\n' | b'\r' | 0x0c => self.at += 1,
            b'-' if next == Some(b'-') && self.dashes_open_a_comment() => self.dash_comment(),
            b'#' if self.rules.hash_comment => self.at = skip_line(self.bytes, self.at + 1),
            b'/' if next == Some(b'*') => self.block_comment(),
            quote @ (b'\'' | b'"') => self.quoted(quote),
            b'`' if self.rules.backtick_identifiers => {
                self.keep_to(skip_quoted(self.bytes, self.at, false));
            }
            b'[' if self.rules.bracket_identifiers => self.bracketed(),
            b'$' if self.rules.dollar_quotes => {
                self.keep_to(skip_dollar_quote(self.bytes, self.at).unwrap_or(self.at + 1));
            }
            0x00..=0x1f | 0x7f => {
                self.differs("a control character");
                self.keep_to(self.at + 1);
            }
            0xef if self.bytes[self.at..].starts_with(&[0xef, 0xbb, 0xbf]) => {
                // SQLite reads a byte-order mark at the start of a token as a space.
                self.differs("an invisible byte-order mark (U+FEFF)");
                self.keep_to(self.at + 3);
            }
            _ => self.keep_to(self.at + 1),
        }
    }

    fn peek(&self, ahead: usize) -> Option<u8> {
        self.bytes.get(self.at + ahead).copied()
    }

    /// Everything up to `end` belongs to the statement.
    fn keep_to(&mut self, end: usize) {
        self.first.get_or_insert(self.at);
        self.last = end;
        self.at = end;
    }

    /// The first difference found is the one that is reported.
    fn differs(&mut self, what: &'static str) {
        self.found.lexer_difference.get_or_insert(what);
    }

    fn end_statement(&mut self) {
        if let Some(start) = self.first.take() {
            self.found.segments.push(Segment {
                raw_start: self.raw_start,
                raw_end: self.at.min(self.bytes.len()),
                start,
                end: self.last,
            });
        }
    }

    /// MySQL wants a space, a control character or the end of the text after the two dashes.
    fn dashes_open_a_comment(&self) -> bool {
        !self.rules.dash_comment_needs_space
            || self
                .peek(2)
                .is_none_or(|b| b.is_ascii_whitespace() || b.is_ascii_control())
    }

    fn dash_comment(&mut self) {
        let from = self.at;
        self.at = skip_line(self.bytes, self.at + 2);
        if self.dialect == Dialect::Postgres && cr_ends_comment(&self.bytes[from..self.at]) {
            self.differs("a carriage return inside a comment");
        }
    }

    fn block_comment(&mut self) {
        let end = skip_block_comment(self.bytes, self.at, self.rules.nested_comments);
        let executes = match self.peek(2) {
            Some(b'!' | b'+') => true,
            Some(b'M') => self.peek(3) == Some(b'!'),
            _ => false,
        };
        if executes && self.rules.executable_comments {
            self.found.executable_comment = true;
            self.keep_to(end);
        } else {
            self.at = end;
        }
    }

    fn quoted(&mut self, quote: u8) {
        if self.dialect == Dialect::Postgres && is_unicode_escape(self.bytes, self.at) {
            self.differs("a Unicode escape (U&)");
            return self.keep_to(skip_quoted(self.bytes, self.at, false));
        }
        let backslash = if quote == b'"' {
            self.rules.double_quote_is_string && self.rules.backslash_strings
        } else {
            self.rules.backslash_strings || self.is_e_string()
        };
        let end = skip_quoted(self.bytes, self.at, backslash);
        if self.dialect == Dialect::Mysql {
            if quote == b'"' {
                self.differs("double-quoted text");
            } else if self.bytes[self.at..end].contains(&b'\\') {
                self.differs("a backslash inside a string");
            }
        }
        self.keep_to(end);
    }

    /// `E'...'`, with the quote at the current position.
    fn is_e_string(&self) -> bool {
        self.rules.e_strings
            && self.at > 0
            && matches!(self.bytes[self.at - 1], b'e' | b'E')
            && (self.at < 2 || !is_ident_byte(self.bytes[self.at - 2]))
    }

    fn bracketed(&mut self) {
        let end = self.bytes[self.at + 1..]
            .iter()
            .position(|&b| b == b']')
            .map_or(self.bytes.len(), |p| self.at + 2 + p);
        self.keep_to(end);
    }
}
