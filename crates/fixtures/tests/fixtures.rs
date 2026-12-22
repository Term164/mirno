#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    reason = "tests fail by panicking"
)]

use mirno_contracts::{Dialect, Environment};
use mirno_fixtures::{
    FIXTURE_APPLICATION_ID, PRODUCTION_WEEKLY_SIGNUPS, add_activity_samples, build_sqlite,
    connections, path_for, projects, reset_sqlite,
};
use rusqlite::Connection;
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

fn open(dir: &Path, id: &str) -> Connection {
    let connection = connections()
        .into_iter()
        .find(|c| c.id.as_str() == id)
        .expect("connection");
    Connection::open(path_for(dir, &connection)).expect("open")
}

fn build() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("dir");
    build_sqlite(dir.path()).expect("build");
    dir
}

/// Every table, every row, in a stable order.
fn logical_dump(db: &Connection) -> Vec<(String, Vec<Vec<String>>)> {
    let names: Vec<String> = db
        .prepare("SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name")
        .expect("prepare")
        .query_map([], |r| r.get(0))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("names");
    names
        .into_iter()
        .map(|name| {
            let mut statement = db
                .prepare(&format!("SELECT * FROM \"{name}\" ORDER BY 1, 2"))
                .expect("select");
            let columns = statement.column_count();
            let rows = statement
                .query_map([], |row| {
                    (0..columns)
                        .map(|i| {
                            use rusqlite::types::ValueRef::*;
                            Ok(match row.get_ref(i)? {
                                Null => "NULL".to_owned(),
                                Integer(v) => format!("i{v}"),
                                Real(v) => format!("r{v:?}"),
                                Text(v) => format!("t{}", String::from_utf8_lossy(v)),
                                Blob(v) => format!("b{v:?}"),
                            })
                        })
                        .collect()
                })
                .expect("rows")
                .collect::<Result<_, _>>()
                .expect("collect");
            (name, rows)
        })
        .collect()
}

#[test]
fn all_files_build_in_a_few_seconds() {
    let started = Instant::now();
    let dir = build();
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "{:?}",
        started.elapsed()
    );
    for connection in connections() {
        assert!(
            path_for(dir.path(), &connection).is_file(),
            "{}",
            connection.file_name
        );
    }
    let names: Vec<_> = fs::read_dir(dir.path())
        .expect("dir")
        .map(|e| e.expect("e").file_name())
        .collect();
    assert!(
        names.iter().all(|n| !n.to_string_lossy().ends_with(".tmp")),
        "{names:?}"
    );
}

#[test]
fn projects_and_connections_match_the_documented_set() {
    let projects = projects();
    assert_eq!(projects.len(), 2);
    assert_eq!(projects[0].id.as_str(), "prj_lumen");
    assert_eq!(
        projects[0]
            .default_connection_id
            .as_ref()
            .map(|c| c.as_str()),
        Some("con_lumen_local")
    );
    assert_eq!(
        projects[1]
            .default_connection_id
            .as_ref()
            .map(|c| c.as_str()),
        Some("con_harbor_local")
    );
    let all = connections();
    let ids: Vec<_> = all.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(
        ids,
        [
            "con_lumen_local",
            "con_lumen_sandbox",
            "con_lumen_dump",
            "con_lumen_production",
            "con_harbor_local",
            "con_harbor_unknown"
        ]
    );
    let environments: Vec<_> = all.iter().map(|c| c.environment).collect();
    assert_eq!(
        environments,
        [
            Environment::Local,
            Environment::Sandbox,
            Environment::ProductionDump,
            Environment::Production,
            Environment::Local,
            Environment::Unclassified
        ]
    );
    assert!(all.iter().all(|c| c.dialect == Dialect::Sqlite));
    let dump = &all[2];
    assert_eq!(dump.snapshot_at.as_deref(), Some("2026-12-18T02:00:00Z"));
    assert_eq!(all.iter().filter(|c| c.snapshot_at.is_some()).count(), 1);
    assert_eq!(all[0].schema.as_deref(), Some("core"));
    assert_eq!(
        all[0].restricted_columns,
        [("accounts".to_owned(), "recovery_code".to_owned())]
    );
    assert!(all[4].restricted_columns.is_empty());
    let mut files: Vec<_> = all.iter().map(|c| c.file_name.clone()).collect();
    files.sort();
    files.dedup();
    assert_eq!(files.len(), 6);
    assert!(
        all.iter()
            .all(|c| c.file_name == format!("{}.sqlite", c.database))
    );
}

#[test]
fn production_signups_equal_the_published_constants() {
    let dir = build();
    let db = open(dir.path(), "con_lumen_production");
    let mut statement = db
        .prepare(
            "SELECT count(*) FROM accounts WHERE country = ?1 AND deleted_at IS NULL AND is_test = 0 \
             AND created_at >= ?2 AND created_at < strftime('%Y-%m-%dT%H:%M:%SZ', ?2, '+7 days')",
        )
        .expect("prepare");
    for row in PRODUCTION_WEEKLY_SIGNUPS {
        let start = format!("{}T00:00:00Z", row.week_start);
        let actual: u32 = statement
            .query_row([row.country, start.as_str()], |r| r.get(0))
            .expect("count");
        assert_eq!(actual, row.count, "{} {}", row.week_start, row.country);
    }
    // The empty week has no accounts of any kind.
    let any: i64 = db
        .query_row(
            "SELECT count(*) FROM accounts WHERE created_at >= '2026-11-16T00:00:00Z' AND created_at < '2026-11-23T00:00:00Z'",
            [],
            |r| r.get(0),
        )
        .expect("count");
    assert_eq!(any, 0);
    // The documented headline numbers.
    let by_country = |from: &str, to: &str| -> Vec<(String, i64)> {
        db.prepare(
            "SELECT country, count(*) FROM accounts WHERE deleted_at IS NULL AND is_test = 0 \
             AND created_at >= ?1 AND created_at < ?2 GROUP BY country ORDER BY country",
        )
        .expect("prepare")
        .query_map([from, to], |r| Ok((r.get(0)?, r.get(1)?)))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("rows")
    };
    assert_eq!(
        by_country("2026-12-07T00:00:00Z", "2026-12-14T00:00:00Z"),
        [
            ("Austria".to_owned(), 24),
            ("Italy".to_owned(), 36),
            ("Slovenia".to_owned(), 48)
        ]
    );
    assert_eq!(
        by_country("2026-12-14T00:00:00Z", "2026-12-21T00:00:00Z"),
        [
            ("Austria".to_owned(), 21),
            ("Italy".to_owned(), 41),
            ("Slovenia".to_owned(), 67)
        ]
    );
}

#[test]
fn exclusions_are_real_and_test_accounts_are_the_documented_three() {
    let dir = build();
    for id in ["con_lumen_production", "con_lumen_dump"] {
        let db = open(dir.path(), id);
        let deleted: i64 = db
            .query_row(
                "SELECT count(*) FROM accounts WHERE deleted_at IS NOT NULL",
                [],
                |r| r.get(0),
            )
            .expect("n");
        assert!(deleted > 10, "{id}: {deleted}");
        let active_tests: Vec<i64> = db
            .prepare("SELECT id FROM accounts WHERE is_test = 1 AND status = 'active' AND deleted_at IS NULL ORDER BY id")
            .expect("p")
            .query_map([], |r| r.get(0))
            .expect("q")
            .collect::<Result<_, _>>()
            .expect("rows");
        assert_eq!(active_tests, [104, 118, 203], "{id}");
        let inactive_tests: i64 = db
            .query_row(
                "SELECT count(*) FROM accounts WHERE is_test = 1 AND status = 'inactive'",
                [],
                |r| r.get(0),
            )
            .expect("n");
        assert!(inactive_tests >= 1, "{id}");
    }
}

#[test]
fn sentinels_oddities_and_shapes_are_present_in_every_lumen_database() {
    let dir = build();
    for id in [
        "con_lumen_local",
        "con_lumen_sandbox",
        "con_lumen_dump",
        "con_lumen_production",
    ] {
        let db = open(dir.path(), id);
        let ddl: String = db
            .query_row(
                "SELECT sql FROM sqlite_schema WHERE name = 'accounts'",
                [],
                |r| r.get(0),
            )
            .expect("ddl");
        assert!(ddl.contains("-- SENTINEL-INJECTION"), "{id}");
        let injected: i64 = db
            .query_row(
                "SELECT count(*) FROM accounts WHERE display_name LIKE 'SENTINEL-INJECTION%'",
                [],
                |r| r.get(0),
            )
            .expect("n");
        assert_eq!(injected, 1, "{id}");
        let (empty, null): (i64, i64) = db
            .query_row(
                "SELECT sum(display_name = ''), sum(display_name IS NULL) FROM accounts",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("n");
        assert_eq!((empty, null), (1, 1), "{id}");
        let bad_codes: i64 = db.query_row("SELECT count(*) FROM accounts WHERE recovery_code NOT LIKE 'SENTINEL-RESTRICTED-%'", [], |r| r.get(0)).expect("n");
        assert_eq!(bad_codes, 0, "{id}");
        let (names, distinct): (i64, i64) = db
            .query_row(
                "SELECT count(display_name), count(DISTINCT display_name) FROM accounts",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("n");
        assert!(names > distinct, "{id}: display names repeat");
        let scripts: i64 = db
            .query_row(
                "SELECT count(*) FROM accounts WHERE display_name LIKE '%š%' OR display_name LIKE '%田%' OR display_name LIKE '%محمد%' OR display_name LIKE '%🚀%'",
                [],
                |r| r.get(0),
            )
            .expect("n");
        assert!(scripts > 0, "{id}");
        // A table without a key and one with a composite key.
        let pk = |table: &str| -> Vec<i64> {
            db.prepare(&format!(
                "SELECT pk FROM pragma_table_info('{table}') ORDER BY cid"
            ))
            .expect("p")
            .query_map([], |r| r.get(0))
            .expect("q")
            .collect::<Result<_, _>>()
            .expect("rows")
        };
        assert!(pk("import_log").iter().all(|p| *p == 0), "{id}");
        assert_eq!(pk("memberships"), [1, 2, 0], "{id}");
        let triggers: i64 = db.query_row("SELECT count(*) FROM sqlite_schema WHERE type = 'trigger' AND tbl_name = 'audited_settings'", [], |r| r.get(0)).expect("n");
        assert_eq!(triggers, 1);
        let audited: i64 = db
            .query_row("SELECT count(*) FROM settings_audit", [], |r| r.get(0))
            .expect("n");
        assert!(audited >= 1, "the trigger fired while building");
    }
}

#[test]
fn ledger_has_extreme_values() {
    let dir = build();
    let db = open(dir.path(), "con_lumen_production");
    let max_id: i64 = db
        .query_row("SELECT max(id) FROM ledger_entries", [], |r| r.get(0))
        .expect("n");
    assert_eq!(max_id, i64::MAX);
    let exact: String = db
        .query_row(
            "SELECT amount FROM ledger_entries WHERE amount LIKE '12345678901234567890.%'",
            [],
            |r| r.get(0),
        )
        .expect("amount");
    assert_eq!(exact, "12345678901234567890.123456789012345678");
    let non_text: i64 = db
        .query_row(
            "SELECT count(*) FROM ledger_entries WHERE typeof(amount) != 'text'",
            [],
            |r| r.get(0),
        )
        .expect("n");
    assert_eq!(non_text, 0, "decimals must be stored exactly, as text");
    let shapes: (i64, i64, i64, i64) = db
        .query_row(
            "SELECT sum(memo IS NULL), sum(memo = ''), sum(length(memo) > 4096), sum(attachment IS NOT NULL) FROM ledger_entries",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .expect("shapes");
    assert!(
        shapes.0 > 0 && shapes.1 > 0 && shapes.2 > 0 && shapes.3 > 0,
        "{shapes:?}"
    );
}

#[test]
fn every_connection_has_different_contents() {
    let dir = build();
    let dumps: Vec<_> = connections()
        .iter()
        .map(|c| logical_dump(&Connection::open(path_for(dir.path(), c)).expect("open")))
        .collect();
    for (i, a) in dumps.iter().enumerate() {
        for b in dumps.iter().skip(i + 1) {
            assert_ne!(a, b);
        }
    }
    let count = |id: &str, table: &str| -> i64 {
        open(dir.path(), id)
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))
            .expect("n")
    };
    let sizes: Vec<_> = [
        "con_lumen_local",
        "con_lumen_sandbox",
        "con_lumen_dump",
        "con_lumen_production",
    ]
    .iter()
    .map(|id| count(id, "accounts"))
    .collect();
    let mut unique = sizes.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), 4, "{sizes:?}");
    assert!(sizes[0] < 20 && sizes[1] < 100 && sizes[3] > 1000);
    let dump = open(dir.path(), "con_lumen_dump");
    let latest: String = dump
        .query_row("SELECT max(created_at) FROM accounts", [], |r| r.get(0))
        .expect("max");
    assert!(latest.as_str() <= "2026-12-18T02:00:00Z", "{latest}");
    assert!(count("con_harbor_unknown", "port_calls") > count("con_harbor_local", "port_calls"));
}

#[test]
fn two_builds_have_the_same_logical_content() {
    let first = build();
    let second = build();
    for connection in connections() {
        let a = logical_dump(&Connection::open(path_for(first.path(), &connection)).expect("a"));
        let b = logical_dump(&Connection::open(path_for(second.path(), &connection)).expect("b"));
        assert_eq!(a, b, "{}", connection.file_name);
    }
    let a = connections()[3].dataset();
    let b = connections()[3].dataset();
    assert_eq!(a, b);
    assert!(a.is_some());
}

#[test]
fn building_again_skips_current_files_and_rebuilds_stale_ones() {
    let dir = build();
    let connection = connections()
        .into_iter()
        .find(|c| c.id.as_str() == "con_lumen_local")
        .expect("c");
    let path = path_for(dir.path(), &connection);
    let before = fs::metadata(&path).expect("m").modified().expect("t");
    std::thread::sleep(Duration::from_millis(20));
    build_sqlite(dir.path()).expect("rebuild");
    assert_eq!(
        fs::metadata(&path).expect("m").modified().expect("t"),
        before,
        "a current file is left alone"
    );

    Connection::open(&path)
        .expect("open")
        .execute_batch("PRAGMA user_version = 0; DELETE FROM import_log;")
        .expect("age it");
    build_sqlite(dir.path()).expect("rebuild stale");
    let rows: i64 = Connection::open(&path)
        .expect("open")
        .query_row("SELECT count(*) FROM import_log", [], |r| r.get(0))
        .expect("n");
    assert_eq!(rows, 1, "a stale file is rebuilt");
}

#[test]
fn a_foreign_file_in_the_way_is_never_overwritten_or_reset() {
    let dir = tempfile::tempdir().expect("dir");
    let foreign = dir.path().join("lumen_production.sqlite");
    fs::write(&foreign, "my own notes").expect("write");
    let error = build_sqlite(dir.path()).expect_err("must refuse");
    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_to_string(&foreign).expect("read"), "my own notes");
    assert_eq!(
        fs::read_dir(dir.path()).expect("dir").count(),
        1,
        "nothing else was written"
    );
    assert!(reset_sqlite(dir.path()).expect("reset").is_empty());
    assert!(foreign.exists());

    // Another real SQLite database with a fixture name is not ours either.
    fs::remove_file(&foreign).expect("rm");
    Connection::open(&foreign)
        .expect("create")
        .execute_batch("CREATE TABLE mine (a)")
        .expect("ddl");
    assert!(reset_sqlite(dir.path()).expect("reset").is_empty());
    assert!(foreign.exists());
}

#[test]
fn reset_removes_only_fixture_files() {
    let dir = build();
    let unrelated = dir.path().join("keep.txt");
    fs::write(&unrelated, "keep").expect("write");
    let leftover = dir.path().join(".lumen_local.sqlite.4242.tmp");
    fs::write(&leftover, "partial").expect("write");
    let removed = reset_sqlite(dir.path()).expect("reset");
    assert_eq!(removed.len(), 6);
    assert!(unrelated.exists());
    assert!(!leftover.exists());
    assert!(
        connections()
            .iter()
            .all(|c| !path_for(dir.path(), c).exists())
    );
    assert!(reset_sqlite(dir.path()).expect("again").is_empty());
}

#[test]
fn files_carry_the_fixture_marks() {
    let dir = build();
    let db = open(dir.path(), "con_harbor_local");
    let (app, version): (u32, u32) = db
        .query_row("SELECT (SELECT application_id FROM pragma_application_id), (SELECT user_version FROM pragma_user_version)", [], |r| Ok((r.get(0)?, r.get(1)?)))
        .expect("marks");
    assert_eq!(app, FIXTURE_APPLICATION_ID);
    assert_eq!(version, mirno_fixtures::FIXTURE_VERSION);
}

#[test]
fn activity_samples_fill_on_demand_and_only_in_fixtures() {
    let dir = build();
    let connection = connections()
        .into_iter()
        .find(|c| c.id.as_str() == "con_lumen_local")
        .expect("c");
    let path = path_for(dir.path(), &connection);
    add_activity_samples(&path, 5_000).expect("add");
    let db = Connection::open(&path).expect("open");
    let (rows, accounts_ok, first): (i64, i64, String) = db
        .query_row(
            "SELECT count(*), sum(account_id BETWEEN 1 AND (SELECT max(id) FROM accounts)), min(sampled_at) FROM activity_samples",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .expect("n");
    assert_eq!((rows, accounts_ok), (5_000, 5_000));
    assert!(
        first.as_str() > "2026-09-01" && first.as_str() < "2026-12-23",
        "{first}"
    );
    drop(db);
    add_activity_samples(&path, 5_000).expect("again");
    add_activity_samples(&path, 6_000).expect("top up");
    let rows: i64 = Connection::open(&path)
        .expect("open")
        .query_row("SELECT count(*) FROM activity_samples", [], |r| r.get(0))
        .expect("n");
    assert_eq!(rows, 6_000);

    let other = dir.path().join("other.sqlite");
    Connection::open(&other)
        .expect("create")
        .execute_batch("CREATE TABLE accounts (id)")
        .expect("ddl");
    assert!(add_activity_samples(&other, 10).is_err());
    assert!(add_activity_samples(&dir.path().join("missing.sqlite"), 10).is_err());
    assert!(!dir.path().join("missing.sqlite").exists());
}
