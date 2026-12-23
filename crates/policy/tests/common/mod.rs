#![allow(dead_code)]

use mirno_contracts::{Classification, Dialect, ErrorCode, ServiceError};
use mirno_policy::{ReadStatement, classify, classify_read};

pub const ALL: [Dialect; 3] = [Dialect::Sqlite, Dialect::Postgres, Dialect::Mysql];

pub fn name(dialect: Dialect) -> &'static str {
    match dialect {
        Dialect::Sqlite => "sqlite",
        Dialect::Postgres => "postgres",
        Dialect::Mysql => "mysql",
    }
}

pub fn read(dialect: Dialect, sql: &str) -> ReadStatement {
    match classify_read(dialect, sql) {
        Ok(read) => read,
        Err(error) => panic!(
            "{} should be accepted but was refused: {error}\n  sql: {sql:.200}",
            name(dialect)
        ),
    }
}

pub fn refusal(dialect: Dialect, sql: &str) -> ServiceError {
    match classify_read(dialect, sql) {
        Ok(read) => panic!(
            "{} should be refused but was accepted: {read:?}\n  sql: {sql:.200}",
            name(dialect)
        ),
        Err(error) => {
            assert!(!error.message.is_empty());
            assert!(
                error.message.ends_with('.'),
                "message is a sentence: {}",
                error.message
            );
            error
        }
    }
}

pub fn refused_with(dialect: Dialect, sql: &str, code: ErrorCode) {
    let error = refusal(dialect, sql);
    assert_eq!(
        error.code,
        code,
        "{} {sql:.200}: {}",
        name(dialect),
        error.message
    );
    // classify must agree that a refused read is never a read.
    assert!(
        !matches!(classify(dialect, sql), Classification::Read { .. }),
        "classify accepted what classify_read refused: {sql:.200}"
    );
}
