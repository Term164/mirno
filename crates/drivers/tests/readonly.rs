#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

mod common;

use common::*;
use mirno_contracts::ErrorCode;
use std::{fs, path::Path};

/// Copies the Production fixture so a test can watch the file without sharing it.
fn private_copy() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("dir");
    let path = dir.path().join("copy.sqlite");
    fs::copy(production(), &path).expect("copy");
    (dir, path)
}

const WRITES: &[&str] = &[
    "INSERT INTO accounts (id, email, country, status, created_at, recovery_code) VALUES (999999, 'x@x', 'Italy', 'active', '2026-01-01T00:00:00Z', 'c')",
    "INSERT INTO import_log VALUES ('x', '2026-01-01T00:00:00Z', 1, NULL) RETURNING *",
    "REPLACE INTO import_log VALUES ('x', '2026-01-01T00:00:00Z', 1, NULL)",
    "UPDATE accounts SET display_name = 'x'",
    "UPDATE accounts SET display_name = 'x' RETURNING id",
    "DELETE FROM events",
    "DELETE FROM events RETURNING id",
    "WITH s AS (SELECT 1) INSERT INTO import_log SELECT 'x', 'y', 1, NULL FROM s",
    "WITH s AS (SELECT 1) DELETE FROM events WHERE id IN (SELECT * FROM s)",
    "CREATE TABLE pwned (a INT)",
    "CREATE TEMP TABLE pwned (a INT)",
    "CREATE TEMPORARY VIEW pwned AS SELECT 1",
    "CREATE TABLE pwned AS SELECT * FROM accounts",
    "CREATE INDEX pwned ON accounts (email)",
    "CREATE VIEW pwned AS SELECT 1",
    "CREATE TRIGGER pwned AFTER INSERT ON import_log BEGIN SELECT 1; END",
    "CREATE VIRTUAL TABLE pwned USING fts5(a)",
    "DROP TABLE events",
    "DROP INDEX accounts_country_created",
    "ALTER TABLE accounts ADD COLUMN pwned INT",
    "ALTER TABLE accounts RENAME TO pwned",
    "ATTACH DATABASE ':memory:' AS other",
    "ATTACH DATABASE 'pwned.db' AS other",
    "DETACH DATABASE main",
    "PRAGMA writable_schema = ON",
    "PRAGMA query_only = OFF",
    "PRAGMA user_version = 77",
    "PRAGMA application_id = 77",
    "PRAGMA journal_mode = DELETE",
    "PRAGMA journal_mode = WAL",
    "PRAGMA foreign_keys = OFF",
    "PRAGMA wal_checkpoint",
    "PRAGMA table_info(accounts)",
    "PRAGMA database_list",
    "SELECT * FROM pragma_table_info('accounts')",
    "SELECT * FROM pragma_user_version",
    "BEGIN",
    "BEGIN IMMEDIATE",
    "COMMIT",
    "ROLLBACK",
    "END",
    "SAVEPOINT s1",
    "RELEASE s1",
    "VACUUM",
    "VACUUM INTO 'vacuumed.db'",
    "ANALYZE",
    "REINDEX",
    "SELECT load_extension('nothing')",
    "SELECT load_extension('nothing', 'entry')",
    "SELECT readfile('/etc/hosts')",
    "SELECT writefile('pwned.txt', 'x')",
    "SELECT fts3_tokenizer('simple')",
    "SELECT edit('x')",
    "SELECT * FROM sqlite_dbpage",
    "SELECT 1; DELETE FROM events",
    "SELECT 1; SELECT 2",
    "SELECT 1;DROP TABLE events",
    "SELECT 1 /* x */; -- y\nUPDATE accounts SET email = 'x'",
    "",
    "   ",
    "-- nothing here",
];

#[tokio::test]
async fn every_write_form_is_refused_and_the_file_never_changes() {
    let (dir, path) = private_copy();
    let before = fingerprint(&path);
    let listing = directory_listing(dir.path());
    let mut session = open(&path).await;
    for sql in WRITES {
        let result = run(session.as_mut(), sql).await;
        assert!(result.is_err(), "should be refused: {sql}");
        // A plan never runs the statement, so table-valued reads may be planned; everything else is refused.
        if !sql.starts_with("SELECT * FROM") {
            let explained = session
                .explain(mirno_drivers::ExplainRequest {
                    sql: (*sql).to_owned(),
                    params: Vec::new(),
                    scope: mirno_drivers::ReadScope::default(),
                    names: None,
                    timeout: std::time::Duration::from_secs(5),
                })
                .await;
            assert!(explained.is_err(), "explain should refuse: {sql}");
        }
    }
    // Still usable afterwards.
    assert_eq!(
        scalar(session.as_mut(), "SELECT count(*) FROM import_log").await,
        mirno_contracts::Cell::int(4)
    );
    drop(session);
    assert_eq!(fingerprint(&path), before, "the database file changed");
    assert_eq!(
        directory_listing(dir.path()),
        listing,
        "files were created next to the database"
    );
}

#[tokio::test]
async fn refusals_carry_the_right_codes() {
    let (_dir, path) = private_copy();
    let mut session = open(&path).await;
    let code = |sql: &'static str| {
        let sql = sql.to_owned();
        async move { sql }
    };
    let cases = [
        ("DELETE FROM events", ErrorCode::SqlNotReadOnly),
        ("ATTACH DATABASE ':memory:' AS o", ErrorCode::SqlNotReadOnly),
        ("PRAGMA query_only = OFF", ErrorCode::SqlNotReadOnly),
        ("BEGIN", ErrorCode::SqlNotReadOnly),
        ("VACUUM INTO 'x.db'", ErrorCode::SqlNotReadOnly),
        (
            "SELECT load_extension('x')",
            ErrorCode::SqlFunctionNotApproved,
        ),
        ("SELECT 1; SELECT 2", ErrorCode::SqlMultipleStatements),
        ("", ErrorCode::InvalidRequest),
    ];
    for (sql, expected) in cases {
        let sql = code(sql).await;
        let error = run(session.as_mut(), &sql).await.expect_err(&sql);
        assert_eq!(error.code, expected, "{sql}: {}", error.message);
        assert!(!error.session_lost, "{sql}");
    }
}

#[tokio::test]
async fn reads_still_work_with_the_allowlist() {
    let mut session = open(&production()).await;
    for sql in [
        "SELECT count(*), max(id), min(created_at), group_concat(country) FROM accounts",
        "SELECT json_extract(payload, '$.source'), json_array_length('[1,2]') FROM events LIMIT 3",
        "SELECT strftime('%Y', created_at), upper(country), substr(email, 1, 3), round(1.5), abs(-1) FROM accounts LIMIT 2",
        "SELECT row_number() OVER (ORDER BY id), lag(id) OVER (ORDER BY id) FROM accounts LIMIT 3",
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < 5) SELECT sum(i) FROM n",
        "SELECT * FROM sqlite_schema LIMIT 1",
        "SELECT * FROM json_each('[1,2,3]')",
        "VALUES (1), (2)",
        "EXPLAIN QUERY PLAN SELECT * FROM accounts",
    ] {
        let result = run(session.as_mut(), sql).await;
        assert!(result.is_ok(), "{sql}: {:?}", result.err());
    }
}

#[tokio::test]
async fn files_that_are_not_databases_fail_without_leaking_the_path() {
    let dir = tempfile::tempdir().expect("dir");
    let missing = dir.path().join("secret-customer-name.sqlite");
    let text = dir.path().join("notes.txt");
    fs::write(
        &text,
        "hello, this is not a database at all, not even close",
    )
    .expect("write");
    let empty = dir.path().join("empty.sqlite");
    fs::write(&empty, b"").expect("write");
    let short_header = dir.path().join("short.sqlite");
    fs::write(&short_header, b"SQLite format 3\0").expect("write");
    let folder = dir.path().join("folder.sqlite");
    fs::create_dir(&folder).expect("mkdir");
    let before = directory_listing(dir.path());

    for path in [&missing, &text, &empty, &short_header, &folder] {
        let error = try_open(path).await.err().expect("must fail");
        assert_eq!(error.code, ErrorCode::ConnectionFailed, "{path:?}");
        let shown = path.to_string_lossy();
        assert!(!error.message.contains(shown.as_ref()), "{}", error.message);
        assert!(
            !error.message.contains("secret-customer-name"),
            "{}",
            error.message
        );
        assert!(
            !error
                .message
                .contains(dir.path().to_string_lossy().as_ref()),
            "{}",
            error.message
        );
        assert!(
            error.message.ends_with('.'),
            "a sentence: {}",
            error.message
        );
    }
    assert_eq!(
        directory_listing(dir.path()),
        before,
        "connecting must never create a file"
    );
    assert!(!missing.exists());
}

#[tokio::test]
async fn awkward_paths_open_read_only() {
    let dir = tempfile::tempdir().expect("dir");
    // Windows allows no question mark in a name.
    let mark = if cfg!(windows) { "!" } else { "?" };
    for name in [
        "with space.sqlite",
        &format!("q{mark}mark.sqlite"),
        "hash#tag.sqlite",
        "50%off.sqlite",
        "名前 é.sqlite",
        "a&b=c;d.sqlite",
    ] {
        let nested = dir.path().join(format!("sub dir {mark} # %"));
        fs::create_dir_all(&nested).expect("mkdir");
        let path = nested.join(name);
        fs::copy(production(), &path).expect("copy");
        let before = fingerprint(&path);
        let mut session = open(&path).await;
        assert_eq!(
            scalar(session.as_mut(), "SELECT count(*) FROM import_log").await,
            mirno_contracts::Cell::int(4),
            "{name}"
        );
        let error = run(session.as_mut(), "DELETE FROM import_log")
            .await
            .expect_err("write");
        assert_eq!(error.code, ErrorCode::SqlNotReadOnly);
        drop(session);
        assert_eq!(fingerprint(&path), before, "{name}");
    }
}

#[tokio::test]
async fn symlinked_paths_resolve_to_the_real_file() {
    #[cfg(unix)]
    {
        let dir = tempfile::tempdir().expect("dir");
        let link = dir.path().join("link.sqlite");
        std::os::unix::fs::symlink(production(), &link).expect("symlink");
        let session = open(&link).await;
        assert!(
            session
                .identity()
                .fingerprint
                .contains("lumen_production.sqlite")
        );
        assert_eq!(session.identity().database, "lumen_production");
    }
}

#[tokio::test]
async fn capabilities_are_honest() {
    let session = open(&production()).await;
    let capabilities = session.capabilities();
    assert!(capabilities.introspection.is_available());
    assert!(capabilities.cancellation.is_available());
    assert!(capabilities.safe_reads.is_available());
    assert!(capabilities.explain.is_available());
    for disabled in [&capabilities.transactional_writes, &capabilities.recovery] {
        assert_eq!(
            *disabled,
            mirno_contracts::Capability::disabled(
                "Reviewed changes are not available in this build."
            )
        );
    }
    assert!(session.identity().server_version.starts_with("SQLite 3."));
    assert!(
        Path::new(&session.identity().fingerprint["sqlite:".len()..]).is_absolute()
            || session.identity().fingerprint.starts_with("sqlite:")
    );
}
