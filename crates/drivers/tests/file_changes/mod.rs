#![allow(dead_code, reason = "each test binary uses a different part")]
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! A small SQLite file, and a change to it from its preview to its commit.

use crate::common::open;
use mirno_contracts::{ChangeAction, Dialect};
use mirno_drivers::{
    ChangeRequest, ChangeSet, ChangeWriter, CommitOutcome, Credentials, DriverError, Endpoint,
    NotApplied, ReadScope, Resolved, ServerIdentity, WriteLimits, WriteRights, open_writer,
};
use rusqlite::Connection;
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::TempDir;

pub const LIMITS: WriteLimits = WriteLimits {
    lock: Duration::from_millis(200),
    write: Duration::from_secs(5),
    commit: Duration::from_secs(5),
    value_max_bytes: 4_096,
};
pub const VALUE_MAX: usize = 100;

pub struct Db {
    _dir: TempDir,
    pub path: PathBuf,
}

pub const SCHEMA: &str = "
CREATE TABLE accounts (
  id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE,
  status TEXT NOT NULL CHECK (status IN ('active', 'inactive')),
  seats INTEGER, score REAL, note TEXT, picture BLOB, code TEXT);
INSERT INTO accounts VALUES
  (104, 'Ana', 'active', 3, 1.5, NULL, x'00ff', 'S-104'),
  (118, 'Bor', 'active', 5, 2.0, 'it''s', NULL, 'S-118'),
  (203, 'Čo', 'active', 8, 0.1, '', NULL, 'S-203'),
  (300, 'Dan', 'inactive', 1, 0.0, 'x', NULL, 'S-300');
CREATE TABLE members (
  team INTEGER NOT NULL, account TEXT NOT NULL REFERENCES accounts (name), role TEXT,
  PRIMARY KEY (team, account));
INSERT INTO members VALUES (1, 'Ana', 'owner'), (1, 'Bor', 'user'), (2, 'Ana', 'user');
CREATE TABLE keyless (a TEXT);
INSERT INTO keyless VALUES ('x');
CREATE TABLE loose (k TEXT PRIMARY KEY, v);
INSERT INTO loose VALUES (NULL, 1), ('a', 2), ('b', x'01');
CREATE TABLE watched (id INTEGER PRIMARY KEY, v TEXT);
INSERT INTO watched VALUES (1, 'x');
CREATE TRIGGER watched_changed AFTER UPDATE ON watched BEGIN INSERT INTO keyless VALUES (NEW.v); END;
CREATE TABLE computed (id INTEGER PRIMARY KEY, v INTEGER, twice INTEGER AS (v * 2));
INSERT INTO computed (id, v) VALUES (1, 2);
CREATE VIEW active AS SELECT * FROM accounts WHERE status = 'active';
CREATE VIRTUAL TABLE places USING rtree(id, x0, x1);
CREATE TABLE exact (id INTEGER PRIMARY KEY, n INT, a ANY) STRICT;
INSERT INTO exact VALUES (1, 1, 'x');
CREATE TABLE many (id INTEGER PRIMARY KEY, v INTEGER);
WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 101)
INSERT INTO many SELECT i, i FROM n;
";

pub fn db() -> Db {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite");
    Connection::open(&path)
        .unwrap()
        .execute_batch(SCHEMA)
        .unwrap();
    Db { _dir: dir, path }
}

pub fn sql(path: &Path, text: &str) {
    Connection::open(path).unwrap().execute_batch(text).unwrap();
}

/// Every row of a table as SQLite writes its values, so a lost bit shows.
pub fn dump(path: &Path, table: &str) -> Vec<String> {
    let db = Connection::open(path).unwrap();
    let columns: Vec<String> = {
        let mut statement = db
            .prepare("SELECT name FROM pragma_table_info(?1)")
            .unwrap();
        statement
            .query_map([table], |row| row.get::<_, String>(0))
            .unwrap()
            .map(|name| format!("typeof({0}) || quote({0})", name.unwrap()))
            .collect()
    };
    let mut statement = db
        .prepare(&format!(
            "SELECT {} FROM {table} ORDER BY 1",
            columns.join(" || ',' || ")
        ))
        .unwrap();
    statement
        .query_map([], |row| row.get(0))
        .unwrap()
        .map(Result::unwrap)
        .collect()
}

pub fn request(text: &str) -> ChangeRequest {
    ChangeRequest {
        statement: mirno_policy::read_change(Dialect::Sqlite, text).unwrap(),
        scope: ReadScope::default(),
        rows_max: 100,
        value_max_bytes: VALUE_MAX,
        timeout: Duration::from_secs(5),
    }
}

pub async fn resolve(path: &Path, text: &str) -> Result<Resolved, DriverError> {
    open(path).await.resolve_change(request(text)).await
}

pub async fn ready(path: &Path, text: &str) -> ChangeSet {
    match resolve(path, text).await.unwrap() {
        Resolved::Ready { set, .. } => *set,
        Resolved::Refused { reason } => panic!("{text}: {reason}"),
    }
}

pub async fn reason(path: &Path, text: &str) -> String {
    match resolve(path, text).await.unwrap() {
        Resolved::Refused { reason } => reason,
        Resolved::Ready { .. } => panic!("{text} was accepted"),
    }
}

pub async fn identity(path: &Path) -> ServerIdentity {
    open(path).await.identity().clone()
}

pub fn endpoint(path: &Path) -> Endpoint {
    Endpoint::Sqlite {
        path: path.to_path_buf(),
    }
}

/// No more than the change needs.
pub fn rights_for(set: &ChangeSet) -> WriteRights {
    match set.action {
        ChangeAction::Update => WriteRights::UpdateRows,
        ChangeAction::Insert | ChangeAction::Delete => WriteRights::EveryRow,
    }
}

pub async fn writer(path: &Path, set: &ChangeSet) -> Box<dyn ChangeWriter> {
    open_writer(
        &endpoint(path),
        &Credentials::default(),
        &identity(path).await,
        rights_for(set),
        set.clone(),
        LIMITS,
    )
    .await
    .unwrap()
}

pub async fn write(path: &Path, set: &ChangeSet) -> Result<CommitOutcome, NotApplied> {
    let mut writer = writer(path, set).await;
    writer.apply().await?;
    Ok(writer.commit().await)
}
