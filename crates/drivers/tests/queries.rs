#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;

use common::*;
use mirno_contracts::{Cell, ColumnType, ErrorCode, QueryParam, TruncationReason};
use mirno_drivers::DriverEvent;
use std::time::{Duration, Instant};
use tokio::sync::mpsc;

const FOREVER: &str =
    "WITH RECURSIVE c(x) AS (SELECT 1 UNION ALL SELECT x + 1 FROM c) SELECT count(*) FROM c";
const SLOW_JOIN: &str = "SELECT count(*) FROM activity_samples a, activity_samples b WHERE a.value * 1.0001 = b.value + 3.0";

fn cell(result: &Collected, row: usize, column: &str) -> Cell {
    let index = result
        .columns
        .iter()
        .position(|c| c.name == column)
        .unwrap_or_else(|| panic!("no column {column}"));
    result.rows[row][index].clone()
}

fn values_db() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("dir");
    let path = make_db(
        dir.path(),
        "values.sqlite",
        r#"
        CREATE TABLE v (
          id INTEGER PRIMARY KEY, i INTEGER, r REAL, dec DECIMAL(38,18), dect DECIMAL TEXT(38,18),
          ts TIMESTAMPTZ, tsn TIMESTAMP, d DATE, t TIME, j JSON, b BOOLEAN, u UUID, bl BLOB, txt TEXT, loose
        );
        INSERT INTO v (id, i, r, dect, ts, tsn, d, t, j, b, u, bl, txt, loose) VALUES
          (1, 9223372036854775807, 0.30000000000000004, '12345678901234567890.123456789012345678',
           '2026-12-22T09:00:00Z', '2026-12-22 09:00:00', '2026-12-22', '09:00:00', '{"a":1}', 1,
           '123e4567-e89b-12d3-a456-426614174000', x'0102', 'plain', 7),
          (2, -9223372036854775808, 1e308, '-0.000000000000000001', '2026-12-22 09:00:00+01:00',
           '2026-12-22T09:00:00.250', '2026-02-30', '25:61', 'not json', 'true', 'nope', zeroblob(1000), 'tab', 'seven'),
          (3, 0, -0.0, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
          (4, 5, 9e999, '1.5', 1767225600, 'someday', NULL, NULL, '[1,2', 0, x'123e4567e89b12d3a456426614174000', NULL, '', 2.5),
          (5, 6, -9e999, NULL, NULL, NULL, NULL, NULL, NULL, 2, NULL, NULL, CAST(x'61ff62' AS TEXT), x'ff'),
          (6, 7, 5e-324, NULL, NULL, NULL, NULL, NULL, NULL, 'maybe', NULL, NULL, replace(hex(zeroblob(3000)), '00', 'aé'), NULL);
        UPDATE v SET dec = 5 WHERE id = 1;
        UPDATE v SET dec = 1.5 WHERE id = 2;
        "#,
    );
    (dir, path)
}

#[tokio::test]
async fn values_keep_their_meaning() {
    let (_dir, path) = values_db();
    let mut session = open(&path).await;
    let all = run(session.as_mut(), "SELECT * FROM v ORDER BY id")
        .await
        .expect("query");

    let types: Vec<_> = all
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.column_type))
        .collect();
    assert!(types.contains(&("dec", ColumnType::Decimal)));
    assert!(types.contains(&("ts", ColumnType::Timestamp)));
    assert!(types.contains(&("loose", ColumnType::Unknown)));
    assert_eq!(all.columns[0].id, "c0");
    assert_eq!(all.columns[2].database_type, "REAL");

    // Integers travel as strings, at the 64-bit extremes too.
    assert_eq!(cell(&all, 0, "i"), Cell::int(i64::MAX));
    assert_eq!(cell(&all, 1, "i"), Cell::int(i64::MIN));
    // REAL keeps the shortest text that round-trips.
    assert_eq!(
        cell(&all, 0, "r"),
        Cell::Float {
            v: "0.30000000000000004".to_owned()
        }
    );
    assert_eq!(
        cell(&all, 1, "r"),
        Cell::Float {
            v: "1e308".to_owned()
        }
    );
    assert_eq!(
        cell(&all, 2, "r"),
        Cell::Float {
            v: "-0.0".to_owned()
        }
    );
    assert_eq!(
        cell(&all, 3, "r"),
        Cell::Float {
            v: "Infinity".to_owned()
        }
    );
    assert_eq!(
        cell(&all, 4, "r"),
        Cell::Float {
            v: "-Infinity".to_owned()
        }
    );
    assert_eq!(
        cell(&all, 5, "r"),
        Cell::Float {
            v: "5e-324".to_owned()
        }
    );
    // Declared decimals stay exact when stored as text; stored numbers are rendered as decimals.
    assert_eq!(
        cell(&all, 0, "dect"),
        Cell::Decimal {
            v: "12345678901234567890.123456789012345678".to_owned()
        }
    );
    assert_eq!(
        cell(&all, 1, "dect"),
        Cell::Decimal {
            v: "-0.000000000000000001".to_owned()
        }
    );
    assert_eq!(cell(&all, 0, "dec"), Cell::Decimal { v: "5".to_owned() });
    assert_eq!(
        cell(&all, 1, "dec"),
        Cell::Decimal {
            v: "1.5".to_owned()
        }
    );
    // Timestamps are recognised from the declared type and report whether they carry an offset.
    assert_eq!(
        cell(&all, 0, "ts"),
        Cell::Timestamp {
            v: "2026-12-22T09:00:00Z".to_owned(),
            zoned: true
        }
    );
    assert_eq!(
        cell(&all, 1, "ts"),
        Cell::Timestamp {
            v: "2026-12-22 09:00:00+01:00".to_owned(),
            zoned: true
        }
    );
    assert_eq!(
        cell(&all, 0, "tsn"),
        Cell::Timestamp {
            v: "2026-12-22 09:00:00".to_owned(),
            zoned: false
        }
    );
    assert_eq!(
        cell(&all, 1, "tsn"),
        Cell::Timestamp {
            v: "2026-12-22T09:00:00.250".to_owned(),
            zoned: false
        }
    );
    assert_eq!(
        cell(&all, 3, "ts"),
        Cell::int(1_767_225_600),
        "an integer in a timestamp column stays an integer"
    );
    assert_eq!(cell(&all, 3, "tsn").clone(), Cell::text("someday"));
    assert_eq!(
        cell(&all, 0, "d"),
        Cell::Date {
            v: "2026-12-22".to_owned()
        }
    );
    assert_eq!(
        cell(&all, 1, "d"),
        Cell::text("2026-02-30"),
        "an impossible date is not a date"
    );
    assert_eq!(
        cell(&all, 0, "t"),
        Cell::Time {
            v: "09:00:00".to_owned()
        }
    );
    assert_eq!(cell(&all, 1, "t"), Cell::text("25:61"));
    // JSON, booleans, UUIDs by declared type.
    assert_eq!(
        cell(&all, 0, "j"),
        Cell::Json {
            v: "{\"a\":1}".to_owned()
        }
    );
    assert_eq!(cell(&all, 1, "j"), Cell::text("not json"));
    assert_eq!(cell(&all, 3, "j"), Cell::text("[1,2"));
    assert_eq!(cell(&all, 0, "b"), Cell::Bool { v: true });
    assert_eq!(cell(&all, 1, "b"), Cell::Bool { v: true });
    assert_eq!(cell(&all, 3, "b"), Cell::Bool { v: false });
    // An integer other than 0 or 1 is shown as stored, not guessed to mean true.
    assert_eq!(cell(&all, 4, "b"), Cell::int(2));
    assert_eq!(cell(&all, 5, "b"), Cell::text("maybe"));
    assert_eq!(
        cell(&all, 0, "u"),
        Cell::Uuid {
            v: "123e4567-e89b-12d3-a456-426614174000".to_owned()
        }
    );
    assert_eq!(cell(&all, 1, "u"), Cell::text("nope"));
    assert_eq!(
        cell(&all, 3, "u"),
        Cell::Uuid {
            v: "123e4567-e89b-12d3-a456-426614174000".to_owned()
        }
    );
    // Blobs carry only their size.
    assert_eq!(cell(&all, 0, "bl"), Cell::Bytes { size: 2 });
    assert_eq!(cell(&all, 1, "bl"), Cell::Bytes { size: 1000 });
    // NULL is not the empty string.
    assert_eq!(cell(&all, 2, "txt"), Cell::Null);
    assert_eq!(cell(&all, 3, "txt"), Cell::text(""));
    assert_ne!(cell(&all, 2, "txt"), cell(&all, 3, "txt"));
    // Untyped columns follow the storage class.
    assert_eq!(cell(&all, 0, "loose"), Cell::int(7));
    assert_eq!(cell(&all, 1, "loose"), Cell::text("seven"));
    assert_eq!(
        cell(&all, 3, "loose"),
        Cell::Float {
            v: "2.5".to_owned()
        }
    );
    assert_eq!(cell(&all, 4, "loose"), Cell::Bytes { size: 1 });
    // Invalid UTF-8 is shown as bytes with their size, never as damaged text.
    assert_eq!(cell(&all, 4, "txt"), Cell::Bytes { size: 3 });
    // Long text is cut on a character boundary and reports its full size.
    match cell(&all, 5, "txt") {
        Cell::Text {
            v,
            truncated,
            bytes,
        } => {
            assert!(truncated);
            assert_eq!(bytes, 9000);
            assert!(v.len() <= 4096 && v.len() > 4090, "{}", v.len());
            assert!(v.starts_with("aéa"));
            assert!(v.ends_with('é') || v.ends_with('a'));
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn expression_columns_have_no_declared_type_and_names_may_repeat() {
    let mut session = open(&production()).await;
    let result = run(
        session.as_mut(),
        "SELECT 1 AS a, 2 AS a, id, id, 1 + 1, 'x' || 'y', CAST(3 AS REAL) FROM accounts LIMIT 1",
    )
    .await
    .expect("query");
    let ids: Vec<_> = result.columns.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(ids, ["c0", "c1", "c2", "c3", "c4", "c5", "c6"]);
    let names: Vec<_> = result.columns.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(&names[..4], ["a", "a", "id", "id"]);
    assert_eq!(result.columns[0].column_type, ColumnType::Unknown);
    assert_eq!(result.columns[2].column_type, ColumnType::Int);
    assert_eq!(result.rows[0][0], Cell::int(1));
    assert_eq!(result.rows[0][1], Cell::int(2));
    assert_eq!(result.rows[0][5], Cell::text("xy"));
    assert_eq!(
        result.rows[0][6],
        Cell::Float {
            v: "3.0".to_owned()
        }
    );
}

#[tokio::test]
async fn a_cut_value_comes_with_its_whole_text() {
    let mut session = open(&production()).await;
    let sql = "SELECT 1 AS id, printf('%.*c', 9000, 'x') AS body, 'short' AS s \
         UNION ALL SELECT 2, printf('%.*c', 3000, 'y'), 'short'";
    let mut query = read_query(sql);
    let whole = run_query(session.as_mut(), query.clone())
        .await
        .expect("query");
    assert_eq!(whole.long, [(0, 1, "x".repeat(9000))]);
    query.long_values.value_max_bytes = 8999;
    let none = run_query(session.as_mut(), query).await.expect("query");
    assert_eq!(none.long, []);
    assert_eq!(none.rows, whole.rows);
}

#[tokio::test]
async fn an_empty_result_still_sends_columns_once() {
    let mut session = open(&production()).await;
    let result = run(session.as_mut(), "SELECT id, email FROM accounts WHERE 0")
        .await
        .expect("query");
    assert_eq!(result.events.len(), 1);
    assert!(matches!(result.events[0], DriverEvent::Columns(_)));
    assert_eq!(result.stats.rows, 0);
    assert_eq!(result.stats.truncated, None);
}

#[tokio::test]
async fn row_limit_truncates_only_when_more_rows_exist() {
    let mut session = open(&production()).await;
    let mut query = read_query("SELECT * FROM import_log");
    query.max_rows = 4;
    let exact = run_query(session.as_mut(), query.clone())
        .await
        .expect("query");
    assert_eq!((exact.rows.len(), exact.stats.truncated), (4, None));
    query.max_rows = 3;
    let cut = run_query(session.as_mut(), query.clone())
        .await
        .expect("query");
    assert_eq!(
        (cut.rows.len(), cut.stats.rows, cut.stats.truncated),
        (3, 3, Some(TruncationReason::RowLimit))
    );
    query.max_rows = 0;
    let none = run_query(session.as_mut(), query).await.expect("query");
    assert_eq!(
        (none.rows.len(), none.stats.truncated),
        (0, Some(TruncationReason::RowLimit))
    );
}

#[tokio::test]
async fn byte_limit_and_batch_bounds() {
    let mut session = open(&production()).await;
    let mut query = read_query("SELECT * FROM events");
    query.max_bytes = 20_000;
    let cut = run_query(session.as_mut(), query).await.expect("query");
    let weight: usize = cut.rows.iter().flatten().map(Cell::weight).sum();
    assert_eq!(cut.stats.truncated, Some(TruncationReason::ByteLimit));
    assert!(weight <= 20_000 && weight > 15_000, "{weight}");

    let mut query = read_query("SELECT * FROM events");
    query.max_rows = u32::MAX;
    query.batch_rows = 100;
    query.batch_bytes = 6_000;
    let batched = run_query(session.as_mut(), query).await.expect("query");
    assert_eq!(batched.stats.truncated, None);
    assert_eq!(batched.rows.len(), 2614);
    assert!(batched.batches.len() > 26);
    for batch in &batched.batches {
        assert!(!batch.is_empty() && batch.len() <= 100);
        let bytes: usize = batch.iter().flatten().map(Cell::weight).sum();
        assert!(bytes <= 6_000, "{bytes}");
    }
}

fn param(value: Option<Cell>, kind: ColumnType) -> QueryParam {
    bind("p", kind, value)
}

#[tokio::test]
async fn bindings_are_typed_and_missing_ones_are_refused() {
    let mut session = open(&production()).await;
    let mut query = read_query(
        "SELECT count(*) FROM accounts WHERE country = ?1 AND is_test = ?2 AND created_at >= ?3 AND id < ?4",
    );
    query.params = vec![
        param(Some(Cell::text("Slovenia")), ColumnType::Text),
        param(Some(Cell::Bool { v: false }), ColumnType::Bool),
        param(
            Some(Cell::Timestamp {
                v: "2026-12-14T00:00:00Z".to_owned(),
                zoned: true,
            }),
            ColumnType::Timestamp,
        ),
        param(Some(Cell::int(100_000)), ColumnType::Int),
    ];
    let bound = run_query(session.as_mut(), query.clone())
        .await
        .expect("query");
    let Cell::Int { v } = &bound.rows[0][0] else {
        panic!("{:?}", bound.rows)
    };
    assert!(v.parse::<i64>().expect("number") > 60);

    query.params[2].value = None;
    let error = run_query(session.as_mut(), query.clone())
        .await
        .expect_err("missing");
    assert_eq!(error.code, ErrorCode::MissingBinding);
    query.params.truncate(2);
    let error = run_query(session.as_mut(), query.clone())
        .await
        .expect_err("too few");
    assert_eq!(error.code, ErrorCode::MissingBinding);

    let mut extra = read_query("SELECT ?1");
    extra.params = vec![
        param(Some(Cell::int(1)), ColumnType::Int),
        param(Some(Cell::int(2)), ColumnType::Int),
    ];
    assert_eq!(
        run_query(session.as_mut(), extra)
            .await
            .expect_err("extra")
            .code,
        ErrorCode::InvalidRequest
    );

    let mut bad = read_query("SELECT ?1");
    bad.params = vec![param(
        Some(Cell::Int {
            v: "99999999999999999999".to_owned(),
        }),
        ColumnType::Int,
    )];
    assert_eq!(
        run_query(session.as_mut(), bad)
            .await
            .expect_err("range")
            .code,
        ErrorCode::InvalidRequest
    );

    let mut null = read_query("SELECT ?1 IS NULL, typeof(?2), typeof(?3), typeof(?4)");
    null.params = vec![
        param(Some(Cell::Null), ColumnType::Text),
        param(
            Some(Cell::Float {
                v: "1.5".to_owned(),
            }),
            ColumnType::Float,
        ),
        param(
            Some(Cell::Decimal {
                v: "1.50".to_owned(),
            }),
            ColumnType::Decimal,
        ),
        param(Some(Cell::Bool { v: true }), ColumnType::Bool),
    ];
    let typed = run_query(session.as_mut(), null).await.expect("query");
    assert_eq!(
        typed.rows[0],
        [
            Cell::int(1),
            Cell::text("real"),
            Cell::text("text"),
            Cell::text("integer")
        ]
    );
}

#[tokio::test]
async fn a_query_times_out_and_the_session_survives() {
    let mut session = open(&production()).await;
    let mut query = read_query(FOREVER);
    query.timeout = Duration::from_millis(250);
    let started = Instant::now();
    let error = run_query(session.as_mut(), query)
        .await
        .expect_err("timeout");
    assert_eq!(error.code, ErrorCode::TimedOut);
    assert!(!error.session_lost);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(
        scalar(session.as_mut(), "SELECT 41 + 1").await,
        Cell::int(42)
    );
}

async fn cancel_after(
    session: &mut dyn mirno_drivers::Session,
    sql: &str,
    delay: Duration,
) -> Duration {
    let handle = session.cancel_handle();
    let mut query = read_query(sql);
    query.timeout = Duration::from_secs(60);
    let (tx, _rx) = mpsc::channel(8);
    let (result, requested) = tokio::join!(session.query(query, tx), async {
        tokio::time::sleep(delay).await;
        let requested = Instant::now();
        assert!(handle.cancel().await, "the engine should accept the cancel");
        requested
    });
    let latency = requested.elapsed();
    eprintln!("cancel latency: {latency:?}");
    let error = result.expect_err("cancelled");
    assert_eq!(error.code, ErrorCode::Cancelled, "{}", error.message);
    assert!(!error.session_lost);
    latency
}

#[tokio::test]
async fn cancel_stops_a_slow_recursive_cte_quickly() {
    let mut session = open(&production()).await;
    let latency = cancel_after(session.as_mut(), FOREVER, Duration::from_millis(200)).await;
    assert!(
        latency < Duration::from_millis(750),
        "cancel took {latency:?}"
    );
    assert_eq!(scalar(session.as_mut(), "SELECT 1").await, Cell::int(1));
}

#[tokio::test]
async fn cancel_stops_a_scan_of_the_million_row_table_quickly() {
    let mut session = open(&big_fixture_dir().join("lumen_production.sqlite")).await;
    assert_eq!(
        scalar(session.as_mut(), "SELECT count(*) FROM activity_samples").await,
        Cell::int(1_000_000)
    );
    let latency = cancel_after(session.as_mut(), SLOW_JOIN, Duration::from_millis(300)).await;
    assert!(
        latency < Duration::from_millis(750),
        "cancel took {latency:?}"
    );
    assert_eq!(scalar(session.as_mut(), "SELECT 2").await, Cell::int(2));
}

#[tokio::test]
async fn cancelling_with_nothing_running_is_not_accepted() {
    let session = open(&production()).await;
    assert!(!session.cancel_handle().cancel().await);
}

#[tokio::test]
async fn a_dropped_receiver_cancels_the_engine_even_mid_scan() {
    let mut session = open(&production()).await;
    for sql in [FOREVER.to_owned(), "SELECT * FROM events".to_owned()] {
        let mut query = read_query(&sql);
        query.timeout = Duration::from_secs(60);
        query.max_rows = u32::MAX;
        query.batch_rows = 1;
        let (tx, mut rx) = mpsc::channel(1);
        let started = Instant::now();
        let (result, ()) = tokio::join!(session.query(query, tx), async move {
            let first = rx.recv().await;
            assert!(matches!(first, Some(DriverEvent::Columns(_))));
            drop(rx);
        });
        let error = result.expect_err("receiver gone");
        assert_eq!(error.code, ErrorCode::Cancelled, "{sql}");
        assert!(
            started.elapsed() < Duration::from_secs(3),
            "{sql}: {:?}",
            started.elapsed()
        );
    }
    assert_eq!(scalar(session.as_mut(), "SELECT 3").await, Cell::int(3));
}

#[tokio::test]
async fn a_stalled_consumer_cannot_hold_the_timeout_hostage() {
    let mut session = open(&big_fixture_dir().join("lumen_production.sqlite")).await;
    let mut query = read_query("SELECT * FROM activity_samples");
    query.timeout = Duration::from_millis(400);
    query.max_rows = u32::MAX;
    query.max_bytes = usize::MAX;
    query.batch_rows = 10;
    let (tx, _rx) = mpsc::channel(1); // nobody reads, so the channel fills at once
    let started = Instant::now();
    let error = session.query(query, tx).await.expect_err("timeout");
    assert_eq!(error.code, ErrorCode::TimedOut);
    assert!(
        started.elapsed() < Duration::from_secs(3),
        "{:?}",
        started.elapsed()
    );
}

#[tokio::test]
async fn a_slow_consumer_gets_every_row_in_order() {
    let mut session = open(&production()).await;
    let mut query = read_query("SELECT id FROM events ORDER BY id");
    query.max_rows = u32::MAX;
    query.batch_rows = 50;
    let (tx, mut rx) = mpsc::channel(1);
    let consume = async {
        let mut ids = Vec::new();
        while let Some(event) = rx.recv().await {
            tokio::time::sleep(Duration::from_millis(2)).await;
            if let DriverEvent::Rows(batch) = event {
                ids.extend(batch.rows.into_iter().map(|r| r[0].clone()));
            }
        }
        ids
    };
    let (stats, ids) = tokio::join!(session.query(query, tx), consume);
    assert_eq!(stats.expect("query").rows, 2614);
    assert_eq!(ids.len(), 2614);
    assert_eq!(ids[0], Cell::int(1));
    assert_eq!(ids[2613], Cell::int(2614));
}

#[tokio::test]
async fn two_sessions_read_the_same_file() {
    let mut a = open(&production()).await;
    let mut b = open(&production()).await;
    let (x, y) = tokio::join!(
        run(a.as_mut(), "SELECT count(*) FROM accounts"),
        run(b.as_mut(), "SELECT count(*) FROM accounts")
    );
    assert_eq!(x.expect("a").rows, y.expect("b").rows);
}

#[tokio::test]
async fn dropping_the_query_future_cancels_it() {
    let mut session = open(&production()).await;
    let mut query = read_query(FOREVER);
    query.timeout = Duration::from_secs(60);
    let (tx, _rx) = mpsc::channel(8);
    let attempt = tokio::time::timeout(Duration::from_millis(200), session.query(query, tx)).await;
    assert!(attempt.is_err(), "the query should still be running");
    let started = Instant::now();
    assert_eq!(scalar(session.as_mut(), "SELECT 5").await, Cell::int(5));
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
}
