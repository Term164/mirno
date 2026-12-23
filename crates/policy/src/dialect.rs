//! What differs between engines, in one place. Each method answers one question for one dialect.

use mirno_contracts::Dialect;
use sqlparser::dialect::{Dialect as SqlDialect, MySqlDialect, PostgreSqlDialect, SQLiteDialect};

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
}
