//! Reads `SHOW GRANTS` and decides whether an account is a verified reader.
//!
//! The parser is strict: a line or a privilege it does not know fails the account. The only rights
//! a verified reader has are `USAGE` on everything, `SELECT` and `SHOW VIEW` on named schemas that
//! are not system schemas, and `SELECT` on the lock list.

use super::guard::engine;
use super::names::{Names, maybe_same, same_column};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Tok {
    Word(String),
    Ident(String),
    Str(String),
    At,
    Dot,
    Star,
    Comma,
    Open,
    Close,
}

fn tokenize(line: &str) -> Option<Vec<Tok>> {
    let mut tokens = Vec::new();
    let mut chars = line.chars().peekable();
    while let Some(&c) = chars.peek() {
        match c {
            c if c.is_whitespace() => {
                chars.next();
            }
            '@' => {
                chars.next();
                tokens.push(Tok::At);
            }
            '.' => {
                chars.next();
                tokens.push(Tok::Dot);
            }
            '*' => {
                chars.next();
                tokens.push(Tok::Star);
            }
            ',' => {
                chars.next();
                tokens.push(Tok::Comma);
            }
            '(' => {
                chars.next();
                tokens.push(Tok::Open);
            }
            ')' => {
                chars.next();
                tokens.push(Tok::Close);
            }
            '`' | '"' | '\'' => {
                chars.next();
                let mut text = String::new();
                loop {
                    let next = chars.next()?;
                    if next == c {
                        if chars.peek() == Some(&c) {
                            chars.next();
                            text.push(c);
                        } else {
                            break;
                        }
                    } else {
                        text.push(next);
                    }
                }
                tokens.push(if c == '\'' {
                    Tok::Str(text)
                } else {
                    Tok::Ident(text)
                });
            }
            c if c.is_ascii_alphabetic() || c == '_' => {
                let mut word = String::new();
                while let Some(&next) = chars.peek() {
                    if next.is_ascii_alphanumeric() || next == '_' {
                        word.push(next.to_ascii_uppercase());
                        chars.next();
                    } else {
                        break;
                    }
                }
                tokens.push(Tok::Word(word));
            }
            _ => return None,
        }
    }
    Some(tokens)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Privilege {
    pub name: String,
    pub columns: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Object {
    Global,
    /// A schema name or a pattern with `%` and `_`.
    Schema(String),
    Table {
        schema: String,
        table: String,
    },
    /// Routines and other object kinds.
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Role {
    pub name: String,
    pub host: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Line {
    Grant {
        privileges: Vec<Privilege>,
        object: Object,
        grant_option: bool,
    },
    Roles {
        roles: Vec<Role>,
        admin_option: bool,
    },
    Proxy,
}

struct Cursor {
    tokens: Vec<Tok>,
    at: usize,
}

impl Cursor {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.at)
    }

    fn peek_at(&self, ahead: usize) -> Option<&Tok> {
        self.tokens.get(self.at + ahead)
    }

    fn next(&mut self) -> Option<Tok> {
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        token
    }

    fn word(&mut self, expected: &str) -> Option<()> {
        match self.next()? {
            Tok::Word(w) if w == expected => Some(()),
            _ => None,
        }
    }

    fn name(&mut self) -> Option<String> {
        match self.next()? {
            Tok::Ident(s) | Tok::Str(s) => Some(s),
            _ => None,
        }
    }

    fn account(&mut self) -> Option<Role> {
        let name = self.name()?;
        match self.next()? {
            Tok::At => {}
            _ => return None,
        }
        let host = self.name()?;
        Some(Role { name, host })
    }

    fn done(&self) -> bool {
        self.at >= self.tokens.len()
    }
}

/// Reads one line of `SHOW GRANTS`. `None` for anything not understood.
pub(crate) fn parse_line(line: &str) -> Option<Line> {
    let mut cursor = Cursor {
        tokens: tokenize(line)?,
        at: 0,
    };
    cursor.word("GRANT")?;
    if matches!(cursor.peek(), Some(Tok::Ident(_))) && matches!(cursor.peek_at(1), Some(Tok::At)) {
        return parse_roles(&mut cursor);
    }
    let mut privileges = Vec::new();
    loop {
        let mut words = Vec::new();
        while let Some(Tok::Word(w)) = cursor.peek() {
            if w == "ON" {
                break;
            }
            words.push(w.clone());
            cursor.next();
        }
        if words.is_empty() {
            return None;
        }
        let columns = if matches!(cursor.peek(), Some(Tok::Open)) {
            cursor.next();
            let mut columns = Vec::new();
            loop {
                columns.push(cursor.name()?);
                match cursor.next()? {
                    Tok::Comma => {}
                    Tok::Close => break,
                    _ => return None,
                }
            }
            Some(columns)
        } else {
            None
        };
        privileges.push(Privilege {
            name: words.join(" "),
            columns,
        });
        match cursor.peek()? {
            Tok::Comma => {
                cursor.next();
            }
            Tok::Word(w) if w == "ON" => break,
            _ => return None,
        }
    }
    cursor.word("ON")?;
    if privileges.iter().any(|p| p.name == "PROXY") {
        return Some(Line::Proxy);
    }
    let object = match cursor.peek()? {
        Tok::Word(_) => {
            while !matches!(cursor.peek(), Some(Tok::Word(w)) if w == "TO") {
                cursor.next()?;
            }
            Object::Other
        }
        Tok::Star => {
            cursor.next();
            if !matches!(cursor.next()?, Tok::Dot) || !matches!(cursor.next()?, Tok::Star) {
                return None;
            }
            Object::Global
        }
        Tok::Ident(_) => {
            let schema = cursor.name()?;
            if !matches!(cursor.next()?, Tok::Dot) {
                return None;
            }
            match cursor.next()? {
                Tok::Star => Object::Schema(schema),
                Tok::Ident(table) => Object::Table { schema, table },
                _ => return None,
            }
        }
        _ => return None,
    };
    cursor.word("TO")?;
    cursor.account()?;
    let grant_option = if cursor.done() {
        false
    } else {
        cursor.word("WITH")?;
        cursor.word("GRANT")?;
        cursor.word("OPTION")?;
        true
    };
    cursor.done().then_some(Line::Grant {
        privileges,
        object,
        grant_option,
    })
}

fn parse_roles(cursor: &mut Cursor) -> Option<Line> {
    let mut roles = Vec::new();
    loop {
        roles.push(cursor.account()?);
        match cursor.next()? {
            Tok::Comma => {}
            Tok::Word(w) if w == "TO" => break,
            _ => return None,
        }
    }
    cursor.account()?;
    let admin_option = if cursor.done() {
        false
    } else {
        cursor.word("WITH")?;
        cursor.word("ADMIN")?;
        cursor.word("OPTION")?;
        true
    };
    cursor.done().then_some(Line::Roles {
        roles,
        admin_option,
    })
}

#[derive(Clone, Copy)]
enum Piece {
    Literal(char),
    One,
    Many,
}

/// Matches a schema name against a grant's schema pattern, ignoring case. Only for decisions that
/// refuse: doubt counts as a match.
fn pattern_matches(pattern: &str, name: &str) -> bool {
    let mut pieces = Vec::new();
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => match chars.next() {
                Some(next) => pieces.push(Piece::Literal(next)),
                None => pieces.push(Piece::Literal('\\')),
            },
            '_' => pieces.push(Piece::One),
            '%' => pieces.push(Piece::Many),
            other => pieces.push(Piece::Literal(other)),
        }
    }
    let name: Vec<char> = name.to_lowercase().chars().collect();
    let folded: Vec<Piece> = pieces
        .into_iter()
        .map(|p| match p {
            Piece::Literal(c) => Piece::Literal(c.to_lowercase().next().unwrap_or(c)),
            other => other,
        })
        .collect();
    fn walk(pieces: &[Piece], name: &[char]) -> bool {
        match pieces.split_first() {
            None => name.is_empty(),
            Some((Piece::Many, rest)) => (0..=name.len()).any(|skip| walk(rest, &name[skip..])),
            Some((Piece::One, rest)) => !name.is_empty() && walk(rest, &name[1..]),
            Some((Piece::Literal(c), rest)) => name.first() == Some(c) && walk(rest, &name[1..]),
        }
    }
    walk(&folded, &name)
}

/// A schema-level grant names a pattern, always: `_` and `%` are wildcards unless escaped, and
/// `performance\_schema` is the same schema as `performance_schema`. The pattern is matched
/// whether or not it looks like one.
fn pattern_touches_system_schema(pattern: &str) -> bool {
    engine::SYSTEM_SCHEMAS
        .iter()
        .any(|system| pattern_matches(pattern, system))
}

/// A table-level grant names its schema literally. An escaped name cannot appear there, but if one
/// did it would be read as the schema it spells, so the pattern check applies as well.
fn literal_touches_system_schema(schema: &str) -> bool {
    engine::SYSTEM_SCHEMAS
        .iter()
        .any(|system| maybe_same(schema, system) || pattern_matches(schema, system))
}

/// What an account may read, as far as `SHOW GRANTS` says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Rights {
    /// False when a line was not understood. Reading rights are then unknown, so every table
    /// counts as readable.
    unknown: bool,
    global_select: bool,
    schemas: Vec<String>,
    tables: Vec<(String, String)>,
    columns: Vec<(String, String, Vec<String>)>,
    lock_list: bool,
    /// `@@global.partial_revokes`, which decides whether a schema name in a grant is a pattern
    /// (off) or the literal name (on). `None` when it was not read.
    partial_revokes: Option<bool>,
    /// The part of these rights that the account holds right now, without the roles it could
    /// still activate. `None` means it is not known, and nothing then counts as active.
    active: Option<Box<Rights>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Access {
    None,
    /// Only these columns.
    Columns(Vec<String>),
    Full,
}

impl Rights {
    #[cfg(test)]
    pub fn can_read_lock_list(&self) -> bool {
        self.lock_list
    }

    /// Records which of these rights are active. `active` is assessed from the grants that apply
    /// to the session now, and the rest of `self` from every grant the account could use.
    pub fn with_active(mut self, active: Rights) -> Self {
        self.active = Some(Box::new(active));
        self
    }

    /// Treats every right as active, for tests that assess a list of grants without roles.
    #[cfg(test)]
    pub fn all_active(self) -> Self {
        let active = Self {
            active: None,
            ..self.clone()
        };
        self.with_active(active)
    }

    /// Records how the server reads schema names in grants.
    pub fn with_partial_revokes(mut self, setting: Option<bool>) -> Self {
        self.partial_revokes = setting;
        self
    }

    /// What the account is known to hold right now, for decisions that let something through.
    /// Built only from the rights that are active and were fully understood, and read with the
    /// server's own rules for names. Nothing is proven when those rights are not known.
    pub fn proven(&self, names: Names) -> Proven {
        let Some(active) = self.active.as_deref().filter(|a| !a.unknown) else {
            return Proven::default();
        };
        Proven {
            names: Some(names),
            global_select: active.global_select,
            schemas: active
                .schemas
                .iter()
                .filter_map(|pattern| literal_schema(pattern, self.partial_revokes))
                .collect(),
            tables: active.tables.clone(),
            columns: active.columns.clone(),
        }
    }

    /// What the account can read of one table, ignoring case so that doubt counts as access.
    pub fn select_access(&self, schema: &str, table: &str) -> Access {
        if self.unknown || self.global_select {
            return Access::Full;
        }
        if self
            .schemas
            .iter()
            .any(|p| pattern_matches(p, schema) || maybe_same(p, schema))
            || self
                .tables
                .iter()
                .any(|(s, t)| maybe_same(s, schema) && maybe_same(t, table))
        {
            return Access::Full;
        }
        let mut granted: Vec<String> = Vec::new();
        for (s, t, columns) in &self.columns {
            if maybe_same(s, schema) && maybe_same(t, table) {
                for column in columns {
                    if !granted.iter().any(|g| same_column(g, column)) {
                        granted.push(column.clone());
                    }
                }
            }
        }
        if granted.is_empty() {
            Access::None
        } else {
            Access::Columns(granted)
        }
    }
}

/// Column names that the active rights grant, by exact matching. The only column list that a
/// check which lets something through may rely on.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ProvenColumns(Vec<String>);

impl ProvenColumns {
    pub fn contains(&self, column: &str) -> bool {
        self.0.iter().any(|c| same_column(c, column))
    }
}

/// The rights an account is known to hold. It has no lenient matching and no inactive roles, so
/// code that lets a statement through cannot be handed more than was proven. The lenient
/// [`Rights`] answers "could this be reached?" and may only be used to refuse. Everything here
/// answers "is this certain?", and answers no when it is not.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Proven {
    /// `None` when nothing is known, and then nothing is proven.
    names: Option<Names>,
    global_select: bool,
    /// Schema grants that name one schema literally. A grant with a wildcard is left out,
    /// because the server may apply another entry to the schema, and with `partial_revokes` the
    /// characters are not wildcards at all.
    schemas: Vec<String>,
    tables: Vec<(String, String)>,
    columns: Vec<(String, String, Vec<String>)>,
}

impl Proven {
    /// True when an active grant gives every column of this table, which is what
    /// `information_schema` then lists completely.
    pub fn reads_whole_table(&self, schema: &str, table: &str) -> bool {
        let Some(names) = self.names else {
            return false;
        };
        self.global_select
            || self.schemas.iter().any(|s| names.same(s, schema))
            || self
                .tables
                .iter()
                .any(|(s, t)| names.same(s, schema) && names.same(t, table))
    }

    /// The columns of one table that active column grants name. `None` when the active rights are
    /// not known, which is not the same as a table with no column grants.
    pub fn column_grants(&self, schema: &str, table: &str) -> Option<ProvenColumns> {
        let names = self.names?;
        let mut granted: Vec<String> = Vec::new();
        for (s, t, columns) in &self.columns {
            if names.same(s, schema) && names.same(t, table) {
                for column in columns {
                    if !granted.iter().any(|g| same_column(g, column)) {
                        granted.push(column.clone());
                    }
                }
            }
        }
        Some(ProvenColumns(granted))
    }
}

/// The schema a grant names, when it names exactly one. With `partial_revokes` on the name is
/// taken as written, backslash included. With it off `\_` and `\%` stand for themselves and any
/// other `_` or `%` is a wildcard. When the setting is not known, a name that any of those
/// readings could change proves nothing.
fn literal_schema(pattern: &str, partial_revokes: Option<bool>) -> Option<String> {
    match partial_revokes {
        Some(true) => Some(pattern.to_owned()),
        None if pattern.contains(['\\', '_', '%']) => None,
        None => Some(pattern.to_owned()),
        Some(false) => {
            let mut name = String::new();
            let mut chars = pattern.chars();
            while let Some(c) = chars.next() {
                match c {
                    '\\' => name.push(chars.next()?),
                    '_' | '%' => return None,
                    other => name.push(other),
                }
            }
            Some(name)
        }
    }
}

/// Why an account is not a verified reader. Ordered by how much it matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Violation {
    NotRecognised,
    Proxy,
    ChangesData,
    Administrative,
    RunsCode,
    GrantOption,
    ReadsEverything,
    SystemSchema,
    NoLockList,
}

impl Violation {
    pub fn reason(self) -> &'static str {
        match self {
            Self::NotRecognised => {
                "The rights of this account could not all be recognised, so they are treated as unsafe."
            }
            Self::Proxy => "This account can act as another account.",
            Self::ChangesData => "This account can change data.",
            Self::Administrative => "This account has administrative rights.",
            Self::RunsCode => "This account can run stored code.",
            Self::GrantOption => "This account can pass its rights on to others.",
            Self::ReadsEverything => "This account can read every database, system ones included.",
            Self::SystemSchema => "This account can read the server's own schemas.",
            Self::NoLockList => {
                "This account cannot read the lock list. Grant it SELECT on performance_schema.metadata_locks."
            }
        }
    }
}

fn classify(privilege: &str) -> Violation {
    match privilege {
        "ALL"
        | "ALL PRIVILEGES"
        | "INSERT"
        | "UPDATE"
        | "DELETE"
        | "CREATE"
        | "DROP"
        | "ALTER"
        | "INDEX"
        | "REFERENCES"
        | "TRIGGER"
        | "CREATE VIEW"
        | "CREATE TEMPORARY TABLES"
        | "LOCK TABLES" => Violation::ChangesData,
        "EXECUTE" | "CREATE ROUTINE" | "ALTER ROUTINE" => Violation::RunsCode,
        "SELECT" => Violation::ReadsEverything,
        "USAGE" | "SHOW VIEW" => Violation::NotRecognised,
        _ => Violation::Administrative,
    }
}

/// Builds the reading rights and finds the first rule an account breaks. `complete` is false when
/// some line could not be parsed.
pub(crate) fn assess(lines: &[Line], complete: bool) -> (Rights, Option<Violation>) {
    let mut rights = Rights {
        unknown: !complete,
        ..Rights::default()
    };
    let mut found: Vec<Violation> = Vec::new();
    if !complete {
        found.push(Violation::NotRecognised);
    }
    for line in lines {
        match line {
            Line::Proxy => found.push(Violation::Proxy),
            Line::Roles { admin_option, .. } => {
                if *admin_option {
                    found.push(Violation::GrantOption);
                }
            }
            Line::Grant {
                privileges,
                object,
                grant_option,
            } => {
                if *grant_option {
                    found.push(Violation::GrantOption);
                }
                assess_grant(privileges, object, &mut rights, &mut found);
            }
        }
    }
    if !rights.lock_list {
        found.push(Violation::NoLockList);
    }
    (rights, found.into_iter().min())
}

fn assess_grant(
    privileges: &[Privilege],
    object: &Object,
    rights: &mut Rights,
    found: &mut Vec<Violation>,
) {
    match object {
        Object::Other => found.push(Violation::NotRecognised),
        Object::Global => {
            for privilege in privileges {
                if privilege.columns.is_some() {
                    found.push(Violation::NotRecognised);
                } else if privilege.name == "SELECT" {
                    rights.global_select = true;
                    found.push(Violation::ReadsEverything);
                } else if privilege.name != "USAGE" {
                    found.push(classify(&privilege.name));
                }
            }
        }
        Object::Schema(schema) => {
            if pattern_touches_system_schema(schema) {
                found.push(Violation::SystemSchema);
            }
            for privilege in privileges {
                match (privilege.name.as_str(), &privilege.columns) {
                    ("SELECT", None) => rights.schemas.push(schema.clone()),
                    ("SHOW VIEW", None) => {}
                    (name, _) => found.push(classify(name)),
                }
            }
        }
        Object::Table { schema, table } => {
            let is_lock_list =
                maybe_same(schema, engine::LOCK_SCHEMA) && maybe_same(table, engine::LOCK_TABLE);
            if is_lock_list {
                let only_select = privileges
                    .iter()
                    .all(|p| p.name == "SELECT" && p.columns.is_none());
                // The grant that the checks rely on must name the table exactly. Another case
                // is a grant on a table that may not exist, and is refused like any system table.
                let exact = schema == engine::LOCK_SCHEMA && table == engine::LOCK_TABLE;
                if only_select && exact {
                    rights.lock_list = true;
                } else {
                    found.push(Violation::SystemSchema);
                }
                return;
            }
            if literal_touches_system_schema(schema) {
                found.push(Violation::SystemSchema);
            }
            for privilege in privileges {
                match (privilege.name.as_str(), &privilege.columns) {
                    ("SELECT", None) => rights.tables.push((schema.clone(), table.clone())),
                    ("SELECT", Some(columns)) => {
                        rights
                            .columns
                            .push((schema.clone(), table.clone(), columns.clone()));
                    }
                    ("SHOW VIEW", None) => {}
                    (name, _) => found.push(classify(name)),
                }
            }
        }
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    fn assess_text(lines: &[&str]) -> (Rights, Option<Violation>) {
        let mut parsed = Vec::new();
        let mut complete = true;
        for line in lines {
            match parse_line(line) {
                Some(line) => parsed.push(line),
                None => complete = false,
            }
        }
        assess(&parsed, complete)
    }

    const LOCKS: &str = "GRANT SELECT ON `performance_schema`.`metadata_locks` TO `r`@`%`";

    #[test]
    fn schema_names_in_grants_follow_the_partial_revokes_setting() {
        let names = Names::from_variable(0).expect("names");
        let lines = [
            "GRANT SELECT ON `a\\_b`.* TO `r`@`%`",
            "GRANT SELECT ON `plain`.* TO `r`@`%`",
            "GRANT SELECT ON `c_d`.* TO `r`@`%`",
            LOCKS,
        ];
        let parsed = |setting: Option<bool>| {
            let (rights, _) = assess_text(&lines);
            rights
                .clone()
                .with_active(rights)
                .with_partial_revokes(setting)
                .proven(names)
        };
        // Off: the escape is removed and a bare underscore is a wildcard.
        let off = parsed(Some(false));
        assert!(off.reads_whole_table("a_b", "t"));
        assert!(!off.reads_whole_table("a\\_b", "t"));
        assert!(off.reads_whole_table("plain", "t"));
        assert!(!off.reads_whole_table("c_d", "t"));
        // On: the name is taken as written, so `a\_b` is a schema with a backslash in it.
        let on = parsed(Some(true));
        assert!(!on.reads_whole_table("a_b", "t"));
        assert!(on.reads_whole_table("a\\_b", "t"));
        assert!(on.reads_whole_table("plain", "t"));
        assert!(on.reads_whole_table("c_d", "t"));
        // Not known: anything that either reading could change proves nothing.
        let unknown = parsed(None);
        assert!(!unknown.reads_whole_table("a_b", "t"));
        assert!(!unknown.reads_whole_table("a\\_b", "t"));
        assert!(!unknown.reads_whole_table("c_d", "t"));
        assert!(unknown.reads_whole_table("plain", "t"));
    }

    #[test]
    fn the_lock_list_grant_must_name_the_table_exactly() {
        let (rights, violation) = assess_text(&[LOCKS]);
        assert!(rights.can_read_lock_list());
        assert_eq!(violation, None);
        let (rights, violation) =
            assess_text(&["GRANT SELECT ON `Performance_Schema`.`Metadata_Locks` TO `r`@`%`"]);
        assert!(!rights.can_read_lock_list());
        assert_eq!(violation, Some(Violation::SystemSchema));
    }

    #[test]
    fn an_escaped_schema_name_is_still_a_system_schema() {
        for schema in [
            "performance\\_schema",
            "information\\_schema",
            "PERFORMANCE\\_SCHEMA",
            "mysql",
            "sys",
            "perf%",
            "performance_schem_",
        ] {
            let line = format!("GRANT SELECT ON `{schema}`.* TO `r`@`%`");
            let (_, violation) = assess_text(&[&line, LOCKS]);
            assert_eq!(violation, Some(Violation::SystemSchema), "{schema}");
        }
        // The escape alone is no reason to refuse a schema that is not a system one.
        let (_, violation) = assess_text(&["GRANT SELECT ON `my\\_app`.* TO `r`@`%`", LOCKS]);
        assert_eq!(violation, None);
        // A table-level grant names its schema literally.
        let (_, violation) = assess_text(&[
            "GRANT SELECT ON `performance_schema`.`threads` TO `r`@`%`",
            LOCKS,
        ]);
        assert_eq!(violation, Some(Violation::SystemSchema));
    }

    #[test]
    fn the_fixture_reader_is_verified() {
        let (rights, violation) = assess_text(&[
            "GRANT USAGE ON *.* TO `r`@`%`",
            "GRANT SELECT (`country`, `id`) ON `app`.`accounts` TO `r`@`%`",
            "GRANT SELECT ON `app`.`events` TO `r`@`%`",
            LOCKS,
        ]);
        assert_eq!(violation, None);
        assert!(rights.can_read_lock_list());
        assert_eq!(
            rights.select_access("app", "accounts"),
            Access::Columns(vec!["country".to_owned(), "id".to_owned()])
        );
        assert_eq!(rights.select_access("app", "events"), Access::Full);
        assert_eq!(rights.select_access("app", "other"), Access::None);
    }

    #[test]
    fn each_broken_rule_is_named() {
        let cases = [
            ("GRANT INSERT ON `app`.* TO `r`@`%`", Violation::ChangesData),
            (
                "GRANT SELECT, UPDATE (`a`) ON `app`.`t` TO `r`@`%`",
                Violation::ChangesData,
            ),
            (
                "GRANT ALL PRIVILEGES ON `app`.* TO `r`@`%`",
                Violation::ChangesData,
            ),
            ("GRANT FILE ON *.* TO `r`@`%`", Violation::Administrative),
            (
                "GRANT BINLOG_ADMIN ON *.* TO `r`@`%`",
                Violation::Administrative,
            ),
            ("GRANT SUPER ON *.* TO `r`@`%`", Violation::Administrative),
            ("GRANT SELECT ON *.* TO `r`@`%`", Violation::ReadsEverything),
            ("GRANT EXECUTE ON `app`.* TO `r`@`%`", Violation::RunsCode),
            (
                "GRANT SELECT ON `app`.* TO `r`@`%` WITH GRANT OPTION",
                Violation::GrantOption,
            ),
            (
                "GRANT USAGE ON *.* TO `r`@`%` WITH GRANT OPTION",
                Violation::GrantOption,
            ),
            ("GRANT PROXY ON ''@'' TO `r`@`%`", Violation::Proxy),
            (
                "GRANT SELECT ON `mysql`.* TO `r`@`%`",
                Violation::SystemSchema,
            ),
            (
                "GRANT SELECT ON `MySQL`.`user` TO `r`@`%`",
                Violation::SystemSchema,
            ),
            (
                "GRANT SELECT ON `sys`.* TO `r`@`%`",
                Violation::SystemSchema,
            ),
            (
                "GRANT SELECT ON `performance_schema`.* TO `r`@`%`",
                Violation::SystemSchema,
            ),
            (
                "GRANT SELECT ON `performance_schema`.`threads` TO `r`@`%`",
                Violation::SystemSchema,
            ),
            (
                "GRANT SELECT, INSERT ON `performance_schema`.`metadata_locks` TO `r`@`%`",
                Violation::SystemSchema,
            ),
            ("GRANT SELECT ON `%`.* TO `r`@`%`", Violation::SystemSchema),
            (
                "GRANT SELECT ON `_ysql`.* TO `r`@`%`",
                Violation::SystemSchema,
            ),
            (
                "GRANT SELECT ON `my%`.* TO `r`@`%`",
                Violation::SystemSchema,
            ),
            (
                "GRANT EXECUTE ON FUNCTION `app`.`f` TO `r`@`%`",
                Violation::NotRecognised,
            ),
            (
                "REVOKE SELECT ON `mysql`.* FROM `r`@`%`",
                Violation::NotRecognised,
            ),
            (
                "GRANT SELECT ON `app`.* TO `r`@`%` AS `root`@`%`",
                Violation::NotRecognised,
            ),
            (
                "GRANT SELECT ON `app`.* TO `r`@`%` garbage",
                Violation::NotRecognised,
            ),
            ("something else", Violation::NotRecognised),
            (
                "GRANT SELECT ON `app`.`t` TO `r`@`%` WITH GRANT",
                Violation::NotRecognised,
            ),
            (
                "GRANT `r2`@`%` TO `r`@`%` WITH ADMIN OPTION",
                Violation::GrantOption,
            ),
        ];
        for (line, expected) in cases {
            let (_, violation) = assess_text(&[line, LOCKS]);
            assert_eq!(violation, Some(expected), "{line}");
        }
        let (_, violation) = assess_text(&["GRANT SELECT ON `app`.* TO `r`@`%`"]);
        assert_eq!(violation, Some(Violation::NoLockList));
        let (_, violation) = assess_text(&[
            "GRANT SELECT ON `app`.* TO `r`@`%`",
            "GRANT SELECT (`a`) ON `performance_schema`.`metadata_locks` TO `r`@`%`",
        ]);
        assert!(violation.is_some());
    }

    #[test]
    fn wildcard_schemas_are_allowed_unless_they_could_match_a_system_schema() {
        for line in [
            "GRANT SELECT ON `lumen\\_%`.* TO `r`@`%`",
            "GRANT SELECT, SHOW VIEW ON `app`.* TO `r`@`%`",
            "GRANT SELECT ON `tenant\\_1`.* TO `r`@`%`",
        ] {
            let (_, violation) = assess_text(&[line, LOCKS]);
            assert_eq!(violation, None, "{line}");
        }
        let (rights, _) = assess_text(&["GRANT SELECT ON `lumen\\_%`.* TO `r`@`%`", LOCKS]);
        assert_eq!(rights.select_access("lumen_prod", "t"), Access::Full);
        assert_eq!(rights.select_access("lumenXprod", "t"), Access::None);
        assert_eq!(rights.select_access("other", "t"), Access::None);
    }

    #[test]
    fn identifiers_may_be_quoted_with_either_quote_and_contain_quotes_and_dots() {
        let line = parse_line("GRANT SELECT ON \"a.b\".\"t\"\"x\" TO \"r\"@\"%\"").expect("parse");
        assert_eq!(
            line,
            Line::Grant {
                privileges: vec![Privilege {
                    name: "SELECT".to_owned(),
                    columns: None
                }],
                object: Object::Table {
                    schema: "a.b".to_owned(),
                    table: "t\"x".to_owned()
                },
                grant_option: false
            }
        );
        let line = parse_line("GRANT SELECT (`a``b`) ON `d`.`t` TO `r`@`%`").expect("parse");
        assert!(matches!(
            line,
            Line::Grant { privileges, .. } if privileges[0].columns == Some(vec!["a`b".to_owned()])
        ));
    }

    #[test]
    fn roles_are_read_and_unknown_rights_make_every_table_readable() {
        assert_eq!(
            parse_line("GRANT `analyst`@`%`, `ops`@`localhost` TO `r`@`%`"),
            Some(Line::Roles {
                roles: vec![
                    Role {
                        name: "analyst".to_owned(),
                        host: "%".to_owned()
                    },
                    Role {
                        name: "ops".to_owned(),
                        host: "localhost".to_owned()
                    }
                ],
                admin_option: false
            })
        );
        let (rights, violation) = assess_text(&["GRANT oops", LOCKS]);
        assert_eq!(violation, Some(Violation::NotRecognised));
        assert_eq!(rights.select_access("any", "table"), Access::Full);
    }

    #[test]
    fn column_and_table_rights_combine_and_ignore_case() {
        let (rights, violation) = assess_text(&[
            "GRANT SELECT (`ID`) ON `App`.`Accounts` TO `r`@`%`",
            "GRANT SELECT (`name`, `id`) ON `app`.`accounts` TO `r`@`%`",
            LOCKS,
        ]);
        assert_eq!(violation, None);
        assert_eq!(
            rights.select_access("APP", "ACCOUNTS"),
            Access::Columns(vec!["ID".to_owned(), "name".to_owned()])
        );
    }
}
