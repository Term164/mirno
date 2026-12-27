//! What differs between engines for the service, in one place. How SQL is read is in
//! `mirno-policy`, and how a server is spoken to in `mirno-drivers`.

use mirno_contracts::Dialect;

/// Where the tables of a connection are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Schemas {
    /// There is one, and it has this name.
    One(&'static str),
    /// The database has several. This one is meant when none is named.
    Several(&'static str),
    /// The database is the schema.
    Database,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EngineRules {
    /// As people write it.
    pub name: &'static str,
    pub schemas: Schemas,
    /// Names that differ only in case name two things. Elsewhere the case of plain letters is ignored.
    pub names_keep_case: bool,
    /// Schemas whose name starts with the prefix in the settings belong to the server.
    pub reserves_a_prefix: bool,
    /// Digits in SQL are read as they stand. Otherwise only whole numbers of 64 bits are, and a
    /// decimal is written as a text to get the type of its column.
    pub keeps_every_digit: bool,
    /// Numbers that are words, such as NaN, exist, and a text is rounded only once.
    pub floats_as_text: bool,
    /// A time is written in UTC and without its zone.
    pub times_without_zone: bool,
    /// Mirno changes a table that has a restricted column.
    pub changes_restricted_tables: bool,
    /// A statement may name a restricted column, and its values come masked. Elsewhere the account
    /// has no right to it, and the whole statement is refused.
    pub masks_restricted_columns: bool,
    /// A right on every table also covers the ones that are created later.
    pub grants_cover_new_tables: bool,
}

impl EngineRules {
    pub(crate) fn of(dialect: Dialect) -> Self {
        match dialect {
            Dialect::Sqlite => Self {
                name: "SQLite",
                schemas: Schemas::One("main"),
                names_keep_case: false,
                reserves_a_prefix: false,
                keeps_every_digit: false,
                floats_as_text: false,
                times_without_zone: false,
                masks_restricted_columns: true,
                changes_restricted_tables: true,
                grants_cover_new_tables: false,
            },
            Dialect::Postgres => Self {
                name: "PostgreSQL",
                schemas: Schemas::Several("public"),
                names_keep_case: true,
                reserves_a_prefix: true,
                keeps_every_digit: true,
                floats_as_text: true,
                times_without_zone: false,
                masks_restricted_columns: false,
                changes_restricted_tables: true,
                grants_cover_new_tables: false,
            },
            Dialect::Mysql => Self {
                name: "MySQL",
                schemas: Schemas::Database,
                names_keep_case: false,
                reserves_a_prefix: false,
                keeps_every_digit: true,
                floats_as_text: false,
                times_without_zone: true,
                masks_restricted_columns: false,
                changes_restricted_tables: false,
                grants_cover_new_tables: true,
            },
        }
    }

    /// The schema that a name without one resolves to. Setup and the runtime both ask this.
    pub(crate) fn default_schema(&self, chosen: Option<&str>, database: &str) -> String {
        match self.schemas {
            Schemas::One(name) => name,
            Schemas::Several(name) => chosen.unwrap_or(name),
            Schemas::Database => chosen.unwrap_or(database),
        }
        .to_owned()
    }

    /// Whether two names are the same to the database.
    pub(crate) fn same_name(&self, a: &str, b: &str) -> bool {
        if self.names_keep_case {
            a == b
        } else {
            a.eq_ignore_ascii_case(b)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_without_a_schema_has_a_place_on_every_engine() {
        let place = |dialect, chosen| EngineRules::of(dialect).default_schema(chosen, "shop");
        assert_eq!(place(Dialect::Sqlite, Some("other")), "main");
        assert_eq!(place(Dialect::Postgres, None), "public");
        assert_eq!(place(Dialect::Postgres, Some("sales")), "sales");
        assert_eq!(place(Dialect::Mysql, None), "shop");
    }

    #[test]
    fn only_postgres_tells_names_apart_by_their_case() {
        let same = |dialect| EngineRules::of(dialect).same_name("Orders", "orders");
        assert!(same(Dialect::Sqlite) && same(Dialect::Mysql));
        assert!(!same(Dialect::Postgres));
    }
}
