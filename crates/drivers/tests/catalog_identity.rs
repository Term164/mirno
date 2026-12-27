#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;

use common::*;
use mirno_contracts::{CatalogTable, ErrorCode, RelationKind};
use std::{
    fs,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(10);

fn table<'a>(tables: &'a [CatalogTable], name: &str) -> &'a CatalogTable {
    tables
        .iter()
        .find(|t| t.name == name)
        .unwrap_or_else(|| panic!("no table {name}"))
}

#[tokio::test]
async fn catalog_describes_the_lumen_schema() {
    let mut session = open(&production()).await;
    let tables = session.catalog(TIMEOUT).await.expect("catalog");
    let names: Vec<_> = tables.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "accounts",
            "audited_settings",
            "events",
            "import_log",
            "ledger_entries",
            "memberships",
            "settings_audit"
        ]
    );
    assert!(
        tables
            .iter()
            .all(|t| t.schema == "main" && t.kind == RelationKind::Table)
    );
    assert!(
        tables
            .iter()
            .flat_map(|t| &t.columns)
            .all(|c| !c.restricted)
    );

    let accounts = table(&tables, "accounts");
    let comment = accounts.comment.as_deref().expect("table comment");
    assert!(comment.starts_with("SENTINEL-INJECTION"), "{comment}");
    assert_eq!(accounts.approximate_rows, Some(1041));
    let status = accounts.columns.iter().find(|c| c.name == "status");
    assert_eq!(status.expect("status").choices, ["active", "inactive"]);
    let id = &accounts.columns[0];
    assert_eq!(
        (id.name.as_str(), id.primary_key_position, id.nullable),
        ("id", Some(1), false)
    );
    let recovery = accounts
        .columns
        .iter()
        .find(|c| c.name == "recovery_code")
        .expect("column");
    assert_eq!(recovery.comment.as_deref(), Some("Restricted."));
    let display = accounts
        .columns
        .iter()
        .find(|c| c.name == "display_name")
        .expect("column");
    assert!(display.nullable && display.comment.is_none());
    assert_eq!(
        accounts
            .columns
            .iter()
            .find(|c| c.name == "is_test")
            .expect("column")
            .database_type,
        "BOOLEAN"
    );
    assert!(
        accounts
            .indexes
            .iter()
            .any(|i| i.name == "accounts_country_created"
                && i.columns == ["country", "created_at"]
                && !i.unique)
    );
    assert!(
        accounts
            .indexes
            .iter()
            .any(|i| i.unique && i.columns == ["email"])
    );

    let events = table(&tables, "events");
    assert_eq!(events.approximate_rows, Some(2614));
    assert_eq!(
        events.comment.as_deref(),
        Some("Product events, one row per action.")
    );
    assert_eq!(events.foreign_keys.len(), 1);
    assert_eq!(events.foreign_keys[0].columns, ["account_id"]);
    assert_eq!(events.foreign_keys[0].referenced_table, "accounts");
    assert_eq!(events.foreign_keys[0].referenced_columns, ["id"]);

    let memberships = table(&tables, "memberships");
    let positions: Vec<_> = memberships
        .columns
        .iter()
        .map(|c| c.primary_key_position)
        .collect();
    assert_eq!(positions, [Some(1), Some(2), None]);
    let import_log = table(&tables, "import_log");
    assert!(
        import_log
            .columns
            .iter()
            .all(|c| c.primary_key_position.is_none())
    );

    let ledger = table(&tables, "ledger_entries");
    assert_eq!(ledger.columns[1].database_type, "DECIMAL TEXT(38,18)");
    assert!(
        ledger.columns[1]
            .comment
            .as_deref()
            .is_some_and(|c| c.starts_with("Exact decimal"))
    );
    assert_eq!(
        table(&tables, "audited_settings").triggers,
        ["audited_settings_changed"]
    );
    assert!(accounts.triggers.is_empty());
}

#[tokio::test]
async fn catalog_reads_views_generated_columns_and_implicit_keys_without_counting_rows() {
    let dir = tempfile::tempdir().expect("dir");
    let path = make_db(
        dir.path(),
        "shapes.sqlite",
        r#"
        CREATE TABLE parent (id INTEGER PRIMARY KEY, code TEXT UNIQUE);
        CREATE TABLE child ( -- Children of parent.
          a INTEGER, b TEXT,
          total INTEGER GENERATED ALWAYS AS (a * 2) VIRTUAL, -- Doubled.
          kept INTEGER GENERATED ALWAYS AS (a + 1) STORED,
          parent_id INTEGER REFERENCES parent,
          PRIMARY KEY (b, a)
        ) WITHOUT ROWID;
        CREATE INDEX child_expr ON child (lower(b), a DESC);
        CREATE VIEW child_view /* Readable child rows. */ AS SELECT a, b FROM child;
        WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 50000)
          INSERT INTO child (a, b) SELECT i, 'row' || i FROM n;
        "#,
    );
    let mut session = open(&path).await;
    let started = Instant::now();
    let tables = session.catalog(TIMEOUT).await.expect("catalog");
    assert!(started.elapsed() < Duration::from_secs(2));
    let child = table(&tables, "child");
    assert_eq!(
        child.approximate_rows, None,
        "no ANALYZE statistics, so no count"
    );
    assert_eq!(child.comment.as_deref(), Some("Children of parent."));
    let generated: Vec<_> = child
        .columns
        .iter()
        .map(|c| (c.name.as_str(), c.generated))
        .collect();
    assert_eq!(
        generated,
        [
            ("a", false),
            ("b", false),
            ("total", true),
            ("kept", true),
            ("parent_id", false)
        ]
    );
    assert_eq!(child.columns[2].comment.as_deref(), Some("Doubled."));
    let keys: Vec<_> = child
        .columns
        .iter()
        .map(|c| c.primary_key_position)
        .collect();
    assert_eq!(keys, [Some(2), Some(1), None, None, None]);
    assert_eq!(
        child.foreign_keys[0].referenced_columns,
        ["id"],
        "implicit target resolves to the primary key"
    );
    assert!(
        child
            .indexes
            .iter()
            .any(|i| i.name == "child_expr" && i.columns == ["(expression)", "a"])
    );

    let view = table(&tables, "child_view");
    assert_eq!(view.kind, RelationKind::View);
    assert_eq!(view.comment.as_deref(), Some("Readable child rows."));
    assert!(view.indexes.is_empty() && view.foreign_keys.is_empty());
    assert_eq!(view.columns.len(), 2);
}

#[tokio::test]
async fn catalog_of_the_million_row_table_is_cheap() {
    let mut session = open(&big_fixture_dir().join("lumen_production.sqlite")).await;
    let started = Instant::now();
    let tables = session.catalog(TIMEOUT).await.expect("catalog");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert_eq!(
        table(&tables, "activity_samples").approximate_rows,
        Some(1_000_000)
    );
}

#[tokio::test]
async fn explain_returns_a_plan_without_running_the_statement() {
    let mut session = open(&big_fixture_dir().join("lumen_production.sqlite")).await;
    let mirno_drivers::Plan { nodes, raw } = session
        .explain(mirno_drivers::ExplainRequest {
            sql: "SELECT * FROM accounts WHERE id = ?1".to_owned(),
            params: Vec::new(),
            scope: mirno_drivers::ReadScope::default(),
            names: None,
            timeout: TIMEOUT,
        })
        .await
        .expect("explain");
    assert_eq!(nodes[0].label, "SEARCH accounts");
    assert!(raw.starts_with("QUERY PLAN\n"), "{raw}");

    // This join would take minutes to run. Planning it must be instant.
    let started = Instant::now();
    let mirno_drivers::Plan { nodes, raw } = session
        .explain(mirno_drivers::ExplainRequest { sql: "SELECT count(*) FROM activity_samples a, activity_samples b WHERE a.value * 1.0001 = b.value + 3.0".to_owned(), params: Vec::new(), scope: mirno_drivers::ReadScope::default(), names: None, timeout: TIMEOUT })
        .await
        .expect("explain");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "{:?}",
        started.elapsed()
    );
    assert!(nodes.iter().any(|n| n.label.starts_with("SCAN")), "{raw}");

    let joined = session
        .explain(mirno_drivers::ExplainRequest { sql: "SELECT * FROM events e JOIN accounts a ON a.id = e.account_id ORDER BY e.occurred_at"
                .to_owned(), params: Vec::new(), scope: mirno_drivers::ReadScope::default(), names: None, timeout: TIMEOUT })
        .await
        .expect("explain");
    assert!(joined.nodes.len() >= 2, "{}", joined.raw);
    let error = session
        .explain(mirno_drivers::ExplainRequest {
            sql: "SELECT FROM WHERE".to_owned(),
            params: Vec::new(),
            scope: mirno_drivers::ReadScope::default(),
            names: None,
            timeout: TIMEOUT,
        })
        .await
        .expect_err("syntax");
    assert_eq!(error.code, ErrorCode::DatabaseError);
}

fn private_copy() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("watched.sqlite");
    fs::copy(fixture_dir().join("lumen_local.sqlite"), &path).expect("copy");
    (dir, path)
}

#[tokio::test]
async fn identity_holds_while_the_file_is_untouched() {
    let (_dir, path) = private_copy();
    let mut session = open(&path).await;
    session.verify_identity().await.expect("first");
    scalar(session.as_mut(), "SELECT 1").await;
    session.verify_identity().await.expect("second");
    let fingerprint = session.identity().fingerprint.clone();
    assert!(
        fingerprint.starts_with("sqlite:") && fingerprint.contains("inode:")
            || fingerprint.contains("index:")
            || fingerprint.contains("fileid:")
    );
    let other = open(&path).await;
    assert_eq!(other.identity().fingerprint, fingerprint);
}

/// Windows does not let anyone replace, move or delete the file of an open connection. The tests
/// after this one are for systems that do.
#[cfg(windows)]
#[tokio::test]
async fn the_file_of_an_open_connection_cannot_be_swapped() {
    let (dir, path) = private_copy();
    let mut session = open(&path).await;
    let replacement = dir.path().join("replacement.sqlite");
    fs::copy(fixture_dir().join("lumen_sandbox.sqlite"), &replacement).expect("copy");
    fs::rename(&replacement, &path).expect_err("replace");
    fs::rename(&path, dir.path().join("moved.sqlite")).expect_err("move");
    fs::remove_file(&path).expect_err("delete");
    session.verify_identity().await.expect("the same file");
}

#[cfg(not(windows))]
#[tokio::test]
async fn a_replaced_file_is_detected_under_an_open_handle() {
    let (dir, path) = private_copy();
    let mut session = open(&path).await;
    let replacement = dir.path().join("replacement.sqlite");
    fs::copy(fixture_dir().join("lumen_sandbox.sqlite"), &replacement).expect("copy");
    fs::rename(&replacement, &path).expect("replace");
    let error = session.verify_identity().await.expect_err("replaced");
    assert_eq!(error.code, ErrorCode::IdentityMismatch);
    assert!(error.session_lost);
    assert!(
        !error
            .message
            .contains(dir.path().to_string_lossy().as_ref())
    );
    // A new session sees the new file, and its identity differs.
    let fresh = open(&path).await;
    assert_ne!(fresh.identity().fingerprint, session.identity().fingerprint);
}

#[cfg(not(windows))]
#[tokio::test]
async fn a_deleted_or_moved_file_is_detected() {
    let (dir, path) = private_copy();
    let mut session = open(&path).await;
    let moved = dir.path().join("moved.sqlite");
    fs::rename(&path, &moved).expect("move");
    assert_eq!(
        session.verify_identity().await.expect_err("moved").code,
        ErrorCode::IdentityMismatch
    );
    fs::rename(&moved, &path).expect("move back");
    session
        .verify_identity()
        .await
        .expect("back in place is the same file");
    fs::remove_file(&path).expect("delete");
    assert_eq!(
        session.verify_identity().await.expect_err("deleted").code,
        ErrorCode::IdentityMismatch
    );
    // The open handle keeps working on the old file, which is exactly why the check exists.
    assert_eq!(
        scalar(session.as_mut(), "SELECT count(*) FROM accounts").await,
        mirno_contracts::Cell::int(14)
    );
}

#[cfg(not(windows))]
#[tokio::test]
async fn a_file_deleted_and_recreated_with_the_same_content_is_a_different_file() {
    let (_dir, path) = private_copy();
    let mut session = open(&path).await;
    let bytes = fs::read(&path).expect("read");
    fs::remove_file(&path).expect("delete");
    fs::write(&path, bytes).expect("recreate");
    assert_eq!(
        session.verify_identity().await.expect_err("recreated").code,
        ErrorCode::IdentityMismatch
    );
}

#[cfg(not(windows))]
#[tokio::test]
async fn a_file_that_stops_being_a_database_is_a_mismatch() {
    let (_dir, path) = private_copy();
    let mut session = open(&path).await;
    fs::remove_file(&path).expect("delete");
    fs::write(&path, "now a text file").expect("write");
    assert_eq!(
        session.verify_identity().await.expect_err("text").code,
        ErrorCode::IdentityMismatch
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_retargeted_symlink_is_detected() {
    let dir = tempfile::tempdir().expect("dir");
    let link = dir.path().join("link.sqlite");
    std::os::unix::fs::symlink(fixture_dir().join("lumen_local.sqlite"), &link).expect("symlink");
    let mut session = open(&link).await;
    session.verify_identity().await.expect("same target");
    fs::remove_file(&link).expect("unlink");
    std::os::unix::fs::symlink(fixture_dir().join("lumen_sandbox.sqlite"), &link).expect("symlink");
    assert_eq!(
        session
            .verify_identity()
            .await
            .expect_err("retargeted")
            .code,
        ErrorCode::IdentityMismatch
    );
}

#[tokio::test]
async fn using_a_closed_session_reports_disconnected_not_a_hang() {
    let session = open(&production()).await;
    let handle = session.cancel_handle();
    drop(session);
    // The worker may take a moment to stop; the handle must never panic or block.
    let _ = tokio::time::timeout(Duration::from_secs(1), handle.cancel())
        .await
        .expect("no hang");
}
