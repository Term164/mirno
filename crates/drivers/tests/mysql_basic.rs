//! The MySQL driver against the shared fixture server: connect, identity, known totals, limits.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;
mod my_support;

use common::{read_query, run, run_query};
use mirno_contracts::{Capability, Cell, ErrorCode};
use mirno_drivers::{ReadScope, SessionRole};
use mirno_fixtures::PRODUCTION_WEEKLY_SIGNUPS;
use my_support::*;

fn int(cell: &Cell) -> i64 {
    match cell {
        Cell::Int { v } => v.parse().expect("int"),
        other => panic!("not an int: {other:?}"),
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn the_fixture_reader_connects_and_the_weekly_signups_match_the_known_totals() {
    let mut session = fixture("lumen_production").await;
    let identity = session.identity().clone();
    assert!(identity.fingerprint.starts_with("mysql:"));
    // Another database on the same server is another database.
    let other = fixture("harbor_local").await;
    assert_ne!(identity.fingerprint, other.identity().fingerprint);
    drop(other);
    assert_eq!(identity.database, "lumen_production");
    assert!(identity.server_version.starts_with("MySQL 8."));
    let caps = session.capabilities();
    assert_eq!(caps.safe_reads, Capability::Available);
    assert_eq!(caps.cancellation, Capability::Available);
    session.verify_identity().await.expect("identity");

    let sql = "SELECT COUNT(*) FROM accounts WHERE country = ? AND deleted_at IS NULL AND is_test = 0 \
               AND created_at >= ? AND created_at < DATE_ADD(?, INTERVAL 7 DAY)";
    for row in PRODUCTION_WEEKLY_SIGNUPS {
        let start = format!("{} 00:00:00", row.week_start);
        let mut query = read_query(sql);
        query.params = vec![
            text_param(row.country),
            text_param(&start),
            text_param(&start),
        ];
        let result = run_query(session.as_mut(), query).await.expect("count");
        assert_eq!(
            int(&result.rows[0][0]),
            i64::from(row.count),
            "{} {}",
            row.week_start,
            row.country
        );
    }
}

fn text_param(value: &str) -> mirno_contracts::QueryParam {
    mirno_contracts::QueryParam {
        label: "p".to_owned(),
        param_type: mirno_contracts::ColumnType::Text,
        value: Some(Cell::Text {
            v: value.to_owned(),
            truncated: false,
            bytes: value.len() as u64,
        }),
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn row_and_byte_limits_stop_with_a_reason_and_leave_the_session_usable() {
    let mut session = fixture("lumen_production").await;
    let mut query = read_query("SELECT id, email FROM events_missing_ok");
    query.sql = "SELECT id FROM events ORDER BY id".to_owned();
    query.max_rows = 10;
    let result = run_query(session.as_mut(), query).await.expect("rows");
    assert_eq!(result.rows.len(), 10);
    assert_eq!(
        result.stats.truncated,
        Some(mirno_contracts::TruncationReason::RowLimit)
    );

    let mut query = read_query("SELECT REPEAT('x', 1000) FROM events");
    query.max_bytes = 5_000;
    query.cell_preview_bytes = 2_000;
    let result = run_query(session.as_mut(), query).await.expect("rows");
    assert!(!result.rows.is_empty() && result.rows.len() < 10);
    assert_eq!(
        result.stats.truncated,
        Some(mirno_contracts::TruncationReason::ByteLimit)
    );

    // Exactly the limit is not a truncation.
    let mut query = read_query("SELECT id FROM events LIMIT 10");
    query.max_rows = 10;
    let result = run_query(session.as_mut(), query).await.expect("rows");
    assert_eq!(result.rows.len(), 10);
    assert_eq!(result.stats.truncated, None);

    let again = run(session.as_mut(), "SELECT COUNT(*) FROM events")
        .await
        .expect("count");
    assert_eq!(int(&again.rows[0][0]), 2614);
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_huge_result_stops_at_the_limit_without_reading_it_all() {
    let mut session = fixture("lumen_production").await;
    let started = std::time::Instant::now();
    let mut query = read_query("SELECT * FROM activity_samples ORDER BY 1");
    query.max_rows = 100;
    let result = run_query(session.as_mut(), query).await.expect("rows");
    assert_eq!(result.rows.len(), 100);
    assert_eq!(
        result.stats.truncated,
        Some(mirno_contracts::TruncationReason::RowLimit)
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(8));
}

#[tokio::test]
#[ignore = "needs a server"]
async fn a_database_name_of_a_system_schema_is_refused() {
    let servers = servers();
    let login = servers.mysql.readers["lumen_production"].clone();
    for name in [
        "mysql",
        "MYSQL",
        "information_schema",
        "performance_schema",
        "sys",
        "",
    ] {
        let error = match connect_as(name, &login, SessionRole::AgentReader).await {
            Ok(_) => panic!("{name} accepted"),
            Err(error) => error,
        };
        assert_eq!(error.code, ErrorCode::ConnectionFailed, "{name}");
    }
}

#[tokio::test]
#[ignore = "needs a server"]
async fn catalog_lists_the_database_with_keys_views_and_columns() {
    let mut session = fixture("lumen_production").await;
    let tables = session
        .catalog(std::time::Duration::from_secs(10))
        .await
        .expect("catalog");
    let accounts = tables
        .iter()
        .find(|t| t.name == "accounts")
        .expect("accounts");
    assert_eq!(accounts.schema, "lumen_production");
    assert!(
        accounts
            .columns
            .iter()
            .any(|c| c.name == "id" && c.primary_key_position == Some(1))
    );
    // The reader has no right on this column, so the server does not describe it.
    assert!(!accounts.columns.iter().any(|c| c.name == "recovery_code"));
    assert!(
        tables
            .iter()
            .any(|t| t.name == "memberships" && !t.foreign_keys.is_empty())
    );
    let _ = ReadScope::default();
}
