#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;

use common::*;
use mirno_contracts::{Cell, ErrorCode};

#[tokio::test]
async fn json_reads_work_including_the_arrow_operators() {
    let mut session = open(&production()).await;
    for (sql, expected) in [
        (
            "SELECT '{\"a\":{\"b\":[1,2,3]}}' -> '$.a.b'",
            Cell::text("[1,2,3]"),
        ),
        (
            "SELECT '{\"a\":{\"b\":[1,2,3]}}' -> '$.a' -> '$.b[1]'",
            Cell::text("2"),
        ),
        ("SELECT '{\"a\":\"x\"}' ->> '$.a'", Cell::text("x")),
        ("SELECT '{\"a\":7}' ->> 'a'", Cell::int(7)),
        ("SELECT json_extract('{\"a\":7}', '$.a')", Cell::int(7)),
        ("SELECT json_array_length('[1,2]')", Cell::int(2)),
    ] {
        let rows = run(session.as_mut(), sql)
            .await
            .unwrap_or_else(|e| panic!("{sql}: {e}"))
            .rows;
        assert_eq!(rows[0][0], expected, "{sql}");
    }
    // The arrows read a column too.
    let rows = run(
        session.as_mut(),
        "SELECT count(*) FROM accounts WHERE '{\"n\":1}' ->> '$.n' = 1",
    )
    .await
    .expect("filter")
    .rows;
    assert!(matches!(rows[0][0], Cell::Int { .. }));
}

#[tokio::test]
async fn allocation_builders_and_functions_that_can_write_are_not_approved() {
    let mut session = open(&production()).await;
    for sql in [
        "SELECT zeroblob(10)",
        // Quadratic in the number of keys, and it cannot be interrupted.
        "SELECT json_patch('{}', '{}')",
        "SELECT jsonb_patch('{}', '{}')",
        "SELECT load_extension('x')",
        "SELECT readfile('/etc/passwd')",
        "SELECT writefile('/tmp/x', 'y')",
        "SELECT fts3_tokenizer('simple')",
        "SELECT last_insert_rowid()",
        "SELECT sqlite_compileoption_get(0)",
    ] {
        let error = run(session.as_mut(), sql).await.expect_err(sql);
        // Either refused by the allowlist, or not built into this engine at all.
        let missing = error.message.starts_with("no such function");
        assert!(
            error.code == ErrorCode::SqlFunctionNotApproved || missing,
            "{sql}: {}",
            error.message
        );
    }
}

/// SQLite names the functions in the defaults of a table when all its columns are read.
#[tokio::test]
async fn a_table_whose_defaults_call_functions_can_be_read() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("defaults.sqlite");
    rusqlite::Connection::open(&path)
        .expect("open")
        .execute_batch(
            "CREATE TABLE notes (id INTEGER PRIMARY KEY, made TEXT DEFAULT CURRENT_TIMESTAMP, \
               day TEXT DEFAULT CURRENT_DATE, at TEXT DEFAULT CURRENT_TIME, \
               token TEXT DEFAULT (lower(hex(randomblob(16)))), n INTEGER DEFAULT (abs(random()))); \
             INSERT INTO notes DEFAULT VALUES;",
        )
        .expect("fixture");
    let mut session = open(&path).await;
    let rows = run(session.as_mut(), "SELECT * FROM notes")
        .await
        .expect("read")
        .rows;
    assert_eq!((rows.len(), rows[0].len()), (1, 6));
}
