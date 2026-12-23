#![allow(dead_code, reason = "each test binary uses a part of this")]

use chrono::{DateTime, Duration, Utc};
use mirno_contracts::{
    Actor, Classification, ConnectionId, Dialect, ErrorCode, Grant, GrantAction, GrantId,
    ProjectId, ServiceError, TableRef, Target, ThreadId,
};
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

pub fn has(found: &ReadStatement, column: &str) -> bool {
    found.columns.iter().any(|c| c == column)
}

/// Whether the statement counts as reading every column.
pub fn star(dialect: Dialect, sql: &str) -> bool {
    has(&read(dialect, sql), "*")
}

pub fn now() -> DateTime<Utc> {
    DateTime::parse_from_rfc3339("2026-06-01T12:00:00Z")
        .unwrap()
        .with_timezone(&Utc)
}

pub fn actor() -> Actor {
    Actor::Agent {
        provider_id: "p".into(),
        thread_id: ThreadId::from("thr_1"),
    }
}

pub fn target(schema: Option<&str>) -> Target {
    Target {
        project_id: ProjectId::from("prj_1"),
        connection_id: ConnectionId::from("con_1"),
        revision: 1,
        database: "app".into(),
        schema: schema.map(str::to_owned),
    }
}

/// Lets [`actor`] run queries on these tables for an hour around [`now`].
pub fn grant(tables: &[(&str, &str)]) -> Grant {
    Grant {
        id: GrantId::from("grt_1"),
        actor: actor(),
        project_id: ProjectId::from("prj_1"),
        connection_id: ConnectionId::from("con_1"),
        revision: 1,
        actions: vec![GrantAction::RunQuery],
        tables: tables
            .iter()
            .map(|(s, n)| TableRef {
                schema: (*s).into(),
                name: (*n).into(),
            })
            .collect(),
        denied_columns: vec![],
        created_at: (now() - Duration::hours(1)).to_rfc3339(),
        expires_at: (now() + Duration::hours(1)).to_rfc3339(),
        revoked_at: None,
    }
}
