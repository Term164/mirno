//! What differs between engines, in one place. Each method answers one question for one dialect.

use mirno_contracts::Dialect;
use sqlparser::dialect::{Dialect as SqlDialect, MySqlDialect, PostgreSqlDialect, SQLiteDialect};

/// Schemas that belong to a MySQL server. No statement and no connection may use one.
pub const MYSQL_SYSTEM_SCHEMAS: [&str; 4] =
    ["mysql", "information_schema", "performance_schema", "sys"];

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

    /// Bare words the server reads as a call that names the session.
    pub(crate) fn reveals_session(self, name: &str) -> bool {
        match self.dialect {
            Dialect::Postgres => matches!(
                name,
                "user"
                    | "current_user"
                    | "session_user"
                    | "current_role"
                    | "current_schema"
                    | "current_catalog"
            ),
            Dialect::Mysql => matches!(name, "current_user" | "session_user" | "system_user"),
            Dialect::Sqlite => false,
        }
    }

    /// Catalog, statistics and settings relations. They hold sampled values and statement text of
    /// restricted columns, and the metadata tools already provide schema information.
    pub(crate) fn is_system_relation(self, schema: &str, name: &str) -> bool {
        let schema = schema.to_lowercase();
        let name = name.to_lowercase();
        match self.dialect {
            Dialect::Postgres => {
                matches!(schema.as_str(), "information_schema" | "pg_catalog")
                    || schema.starts_with("pg_")
                    // Extensions put pg_stat_statements and similar views in any schema.
                    || name.starts_with("pg_")
            }
            Dialect::Mysql => MYSQL_SYSTEM_SCHEMAS.contains(&schema.as_str()),
            Dialect::Sqlite => {
                name.starts_with("sqlite_")
                    || name.starts_with("pragma_")
                    || matches!(name.as_str(), "dbstat")
            }
        }
    }

    /// Whether a placeholder is positional, as opposed to named.
    pub(crate) fn is_positional_placeholder(self, text: &str) -> bool {
        match self.dialect {
            Dialect::Postgres => text
                .strip_prefix('$')
                .is_some_and(|d| !d.is_empty() && d.bytes().all(|b| b.is_ascii_digit())),
            Dialect::Sqlite => text
                .strip_prefix('?')
                .is_some_and(|d| d.bytes().all(|b| b.is_ascii_digit())),
            Dialect::Mysql => text == "?",
        }
    }
}

/// Types that turn a string into a catalog object, which would hide a table name from the check.
const CATALOG_TYPES: &[&str] = &[
    "regclass",
    "regproc",
    "regprocedure",
    "regoper",
    "regoperator",
    "regtype",
    "regconfig",
    "regdictionary",
    "regnamespace",
    "regrole",
    "regcollation",
    "aclitem",
];

/// Whether a type, by its last name in lower case, looks something up in the catalog. PostgreSQL
/// names the array of a type with underscores in front.
pub(crate) fn is_catalog_type(name: &str) -> bool {
    CATALOG_TYPES.contains(&name.trim_start_matches('_'))
}
