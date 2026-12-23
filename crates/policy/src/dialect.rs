//! What differs between engines, in one place. Each method answers one question for one dialect.

use mirno_contracts::Dialect;
use sqlparser::dialect::{Dialect as SqlDialect, MySqlDialect, PostgreSqlDialect, SQLiteDialect};

/// Lexical rules that differ between engines.
#[derive(Clone, Copy)]
pub(crate) struct Rules {
    pub(crate) nested_comments: bool,
    pub(crate) hash_comment: bool,
    pub(crate) dash_comment_needs_space: bool,
    /// `\` escapes inside every quoted string.
    pub(crate) backslash_strings: bool,
    /// `"..."` is a string rather than an identifier.
    pub(crate) double_quote_is_string: bool,
    /// `E'...'` strings use `\` escapes.
    pub(crate) e_strings: bool,
    pub(crate) dollar_quotes: bool,
    pub(crate) backtick_identifiers: bool,
    pub(crate) bracket_identifiers: bool,
    /// `/*! ... */` and `/*+ ... */` are executed by the server.
    pub(crate) executable_comments: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct DialectRules {
    dialect: Dialect,
}

impl DialectRules {
    pub(crate) fn of(dialect: Dialect) -> Self {
        Self { dialect }
    }

    pub(crate) fn parser(self) -> Box<dyn SqlDialect> {
        match self.dialect {
            Dialect::Sqlite => Box::new(SQLiteDialect {}),
            Dialect::Postgres => Box::new(PostgreSqlDialect {}),
            Dialect::Mysql => Box::new(MySqlDialect {}),
        }
    }

    pub(crate) fn scan_rules(self) -> Rules {
        match self.dialect {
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
}
