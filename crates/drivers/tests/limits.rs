#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;

use common::*;
use mirno_contracts::{Cell, ErrorCode};
use std::time::{Duration, Instant};

const BIG: &str = "WITH big(h) AS MATERIALIZED (SELECT printf('%.*c', 8000000, '0'))";

/// Statements built to make one function call as slow as possible on the largest strings the
/// connection allows. Each must finish, or be refused, well inside the budget.
fn worst_cases() -> Vec<String> {
    let like = format!("{}%1", "%0".repeat(31));
    let glob = format!("{}*1", "*0".repeat(31));
    [
        "SELECT instr(h, substr(h, 1, 3999999) || '1') FROM big".to_owned(),
        "SELECT instr(h, substr(h, 1, 1000000) || '1') FROM big".to_owned(),
        "SELECT length(replace(h, substr(h, 1, 3999999) || '1', 'x')) FROM big".to_owned(),
        "SELECT length(replace(h, '0', '00')) FROM big".to_owned(),
        "SELECT length(replace(h, '00', '')) FROM big".to_owned(),
        "SELECT length(trim(h, substr(h, 1, 3999999) || '1')) FROM big".to_owned(),
        "SELECT length(ltrim(h, printf('%.*c', 2000000, '0') || '1')) FROM big".to_owned(),
        "SELECT length(rtrim(h, printf('%.*c', 2000000, '0') || '1')) FROM big".to_owned(),
        format!("SELECT h LIKE '{like}' FROM big"),
        format!("SELECT h GLOB '{glob}' FROM big"),
        "SELECT h LIKE '%' || substr(h, 1, 60) || '1' FROM big".to_owned(),
        "SELECT length(upper(h) || lower(h)) FROM big".to_owned(),
        "SELECT length(hex(h)) FROM big".to_owned(),
        "SELECT length(printf('%s', h)) FROM big".to_owned(),
        "SELECT length(quote(h)) FROM big".to_owned(),
        "SELECT soundex(h) FROM big".to_owned(),
        "SELECT json_valid(json_array(h)) FROM big".to_owned(),
        "SELECT length(json_quote(h)) FROM big".to_owned(),
        "SELECT length(printf('%.*c', 8000000, 'a'))".to_owned(),
        "SELECT length(printf('%*d', 8000000, 1))".to_owned(),
        "SELECT length(h || h || h) FROM big".to_owned(),
        "SELECT count(*) FROM json_each('[' || replace(printf('%.*c', 2000000, '0'), '00', '1,') || '1]')".to_owned(),
        "SELECT json_patch('{}', '{}')".to_owned(),
    ]
    .into_iter()
    .map(|sql| if sql.contains(" big") { format!("{BIG} {sql}") } else { sql })
    .collect()
}

#[tokio::test]
async fn no_single_function_call_can_outrun_the_timeout() {
    let mut session = open(&production()).await;
    let mut worst = Duration::ZERO;
    for sql in worst_cases() {
        let mut query = read_query(&sql);
        query.timeout = Duration::from_millis(100);
        let started = Instant::now();
        let result = run_query(session.as_mut(), query).await;
        let took = started.elapsed();
        worst = worst.max(took);
        eprintln!("{took:>10.1?}  {}", &sql[..sql.len().min(110)]);
        // Finishing, timing out and being refused are all fine; running long is not.
        assert!(took < Duration::from_millis(1500), "{sql}: {took:?}");
        if let Err(error) = result {
            assert!(
                matches!(
                    error.code,
                    ErrorCode::TimedOut
                        | ErrorCode::DatabaseError
                        | ErrorCode::SqlFunctionNotApproved
                ),
                "{sql}: {error:?}"
            );
            // On a slow machine a statement can outlast the grace, and its connection is given up.
            if error.session_lost {
                session = open(&production()).await;
            }
        }
    }
    eprintln!("worst single statement: {worst:?}");
}

#[tokio::test]
async fn cancel_returns_promptly_while_a_large_value_is_being_processed() {
    let mut session = open(&production()).await;
    let sql = format!(
        "{BIG} SELECT count(*) FROM big, (WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) SELECT x FROM c) WHERE length(upper(h)) > 0"
    );
    let handle = session.cancel_handle();
    let mut query = read_query(&sql);
    query.timeout = Duration::from_secs(60);
    let (tx, _rx) = tokio::sync::mpsc::channel(4);
    let (result, latency) = tokio::join!(session.query(query, tx), async {
        tokio::time::sleep(Duration::from_millis(300)).await;
        let at = Instant::now();
        handle.cancel().await;
        at
    });
    assert_eq!(result.expect_err("cancelled").code, ErrorCode::Cancelled);
    assert!(
        latency.elapsed() < Duration::from_millis(1500),
        "{:?}",
        latency.elapsed()
    );
}

#[tokio::test]
async fn a_stored_value_above_the_limit_is_a_clear_error_not_a_wrong_result() {
    let dir = tempfile::tempdir().expect("dir");
    let path = make_db(
        dir.path(),
        "large.sqlite",
        "CREATE TABLE t (id INTEGER PRIMARY KEY, b BLOB, small TEXT);
         INSERT INTO t VALUES (1, zeroblob(9000000), 'x'), (2, zeroblob(100000), 'y');",
    );
    let mut session = open(&path).await;
    // Reading the value, or a row it sits in, is refused with a clear sentence.
    for sql in [
        "SELECT b FROM t WHERE id = 1",
        "SELECT hex(b) FROM t WHERE id = 1",
    ] {
        let error = run(session.as_mut(), sql).await.expect_err(sql);
        assert_eq!(error.code, ErrorCode::DatabaseError, "{sql}");
        assert_eq!(
            error.message, "A value is larger than this connection reads or builds.",
            "{sql}"
        );
    }
    // Anything that does answer must answer correctly: never a truncated or wrong value.
    for (sql, expected) in [
        ("SELECT length(b) FROM t WHERE id = 1", Cell::int(9_000_000)),
        ("SELECT small FROM t WHERE id = 1", Cell::text("x")),
    ] {
        match run(session.as_mut(), sql).await {
            Ok(result) => assert_eq!(result.rows[0][0], expected, "{sql}"),
            Err(error) => assert_eq!(
                error.message, "A value is larger than this connection reads or builds.",
                "{sql}"
            ),
        }
    }
    // Rows under the limit still read normally.
    assert_eq!(
        scalar(session.as_mut(), "SELECT length(b) FROM t WHERE id = 2").await,
        Cell::int(100_000)
    );
    // Building a value over the limit fails the same way.
    let error = run(
        session.as_mut(),
        "SELECT length(printf('%.*c', 9000000, 'a'))",
    )
    .await
    .expect_err("zeroblob");
    assert_eq!(
        error.message,
        "A value is larger than this connection reads or builds."
    );
}

#[tokio::test]
async fn the_same_answers_as_the_built_ins_on_ordinary_data() {
    let mut session = open(&production()).await;
    let rows = run(
        session.as_mut(),
        "SELECT instr(email, '@'), replace(email, 'lumen', 'x'), trim('  a '), ltrim(country, 'S'), rtrim(country, 'a') FROM accounts WHERE id = 1",
    )
    .await
    .expect("query")
    .rows;
    assert_eq!(rows[0][0], Cell::int(10));
    assert_eq!(rows[0][1], Cell::text("user00001@x.example"));
    assert_eq!(rows[0][2], Cell::text("a"));
}
