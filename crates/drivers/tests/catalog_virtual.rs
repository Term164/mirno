#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

//! A virtual table whose module cannot report columns is listed without them, and the rest of the
//! catalog is still read.

mod common;

use common::*;
use std::time::Duration;

#[tokio::test]
async fn a_virtual_table_that_cannot_report_columns_is_listed_without_them() {
    let dir = tempfile::tempdir().expect("dir");
    let path = make_db(
        dir.path(),
        "virtual.sqlite",
        "CREATE VIRTUAL TABLE tree USING rtree(id, x0, x1);
         PRAGMA writable_schema = ON;
         INSERT INTO sqlite_schema VALUES ('table', 'lost', 'lost', 0,
           'CREATE VIRTUAL TABLE lost USING no_such_module(a)');
         INSERT INTO sqlite_schema VALUES ('table', 'broken', 'broken', 0,
           'CREATE VIRTUAL TABLE broken USING rtree(id)');
         CREATE TABLE plain (a INTEGER);",
    );
    let mut session = open(&path).await;
    let tables = session
        .catalog(Duration::from_secs(5))
        .await
        .expect("catalog");
    let columns = |name: &str| {
        tables
            .iter()
            .find(|table| table.name == name)
            .unwrap_or_else(|| panic!("{name} is listed"))
            .columns
            .len()
    };
    assert_eq!(columns("tree"), 0);
    assert_eq!(columns("lost"), 0);
    assert_eq!(columns("broken"), 0);
    assert_eq!(columns("plain"), 1);
}
