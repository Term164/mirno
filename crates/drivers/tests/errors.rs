#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;

use common::*;
use mirno_contracts::ErrorCode;
use mirno_drivers::ReadScope;
use std::time::Duration;

const SENTINEL: &str = "SENTINEL-ERRVAL-9137";

fn db() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("dir");
    let path = make_db(
        dir.path(),
        "errors.sqlite",
        &format!(
            "CREATE TABLE t (id INTEGER PRIMARY KEY, txt TEXT, n INTEGER);
             INSERT INTO t VALUES (1, '{SENTINEL}', 9223372036854775807), (2, '{SENTINEL}', 1);
             CREATE VIEW broken AS SELECT * FROM missing_table;"
        ),
    );
    (dir, path)
}

#[tokio::test]
async fn execution_errors_never_quote_stored_values() {
    let (_dir, path) = db();
    let mut session = open(&path).await;
    let queries = [
        "SELECT json_extract('{\"a\":1}', txt) FROM t",
        "SELECT json_extract(txt, '$') FROM t",
        "SELECT json(txt) FROM t",
        "SELECT json_array_length(txt) FROM t",
        "SELECT txt -> txt FROM t",
        "SELECT txt ->> '$.a' FROM t",
        "SELECT * FROM json_each(txt)",
        "SELECT * FROM json_tree(txt)",
        "SELECT json_set(txt, '$.a', 1) FROM t",
        "SELECT json_insert('{}', txt, 1) FROM t",
        "SELECT sum(n) FROM t",
        "SELECT abs(n - 1 - 9223372036854775807 - 1) FROM t WHERE id = 1 AND txt = txt",
        "SELECT txt MATCH txt FROM t",
        "SELECT txt LIKE txt || txt || txt || txt || txt || txt || txt || txt || txt || txt || txt || txt FROM t",
        "SELECT printf(txt, txt) FROM t",
        "SELECT zeroblob(n) FROM t WHERE id = 1",
        "SELECT unhex(txt), likelihood(1, txt) FROM t",
        "SELECT strftime(txt, txt) FROM t",
        "SELECT date(txt, txt) FROM t",
        "SELECT round(n, txt) FROM t",
        "SELECT char(txt) FROM t",
        "SELECT substr(txt, n, n) FROM t",
        "SELECT nosuchfunction(txt) FROM t",
        "SELECT txt FROM t WHERE json_extract(txt, txt)",
    ];
    for sql in queries {
        if let Err(error) = run(session.as_mut(), sql).await {
            assert!(
                !error.message.contains("SENTINEL"),
                "{sql}: {}",
                error.message
            );
            assert!(!error.message.contains("9137"), "{sql}: {}", error.message);
        }
        let planned = session
            .explain(mirno_drivers::ExplainRequest {
                sql: sql.to_owned(),
                params: Vec::new(),
                scope: ReadScope::default(),
                names: None,
                timeout: Duration::from_secs(5),
            })
            .await;
        if let Err(error) = planned {
            assert!(
                !error.message.contains("SENTINEL"),
                "{sql}: {}",
                error.message
            );
        }
    }
    // The ones that definitely fail at run time give fixed sentences.
    let error = run(session.as_mut(), "SELECT json_extract('{}', txt) FROM t")
        .await
        .expect_err("path error");
    assert_eq!(error.code, ErrorCode::DatabaseError);
    assert_eq!(
        error.message,
        "A JSON function received text that is not valid JSON or not a valid path."
    );
    let error = run(session.as_mut(), "SELECT json(txt) FROM t")
        .await
        .expect_err("malformed");
    assert_eq!(
        error.message,
        "A JSON function received text that is not valid JSON or not a valid path."
    );
    let error = run(session.as_mut(), "SELECT sum(n) FROM t")
        .await
        .expect_err("overflow");
    assert_eq!(error.message, "An integer calculation overflowed.");
    assert!(
        !session
            .catalog(Duration::from_secs(5))
            .await
            .map_or_else(|e| e.message, |t| format!("{t:?}"))
            .contains("SENTINEL")
    );
}

#[tokio::test]
async fn prepare_errors_are_cleaned_and_capped() {
    let (_dir, path) = db();
    let mut session = open(&path).await;
    let long = "x".repeat(5_000);
    let sql = format!("SELECT {long} FROM t");
    let error = run(session.as_mut(), &sql)
        .await
        .expect_err("no such column");
    assert!(
        error.message.chars().count() <= 245,
        "{}",
        error.message.len()
    );
    assert!(error.message.chars().all(|c| !c.is_control()));
    let error = run(session.as_mut(), "SELECT * FROM broken")
        .await
        .expect_err("broken view");
    assert_eq!(error.code, ErrorCode::DatabaseError);
    assert!(!error.message.contains('\n'));
    let error = run(session.as_mut(), "SELECT * FROM \"line\nbreak\"")
        .await
        .expect_err("column");
    assert!(!error.message.contains('\n'));
}
