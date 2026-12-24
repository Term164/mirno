#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Reviewed changes on SQLite: what a preview says, what the writer does, and what is left after a
//! conflict, a refusal or a process that was killed.

mod common;

use common::{open, try_open};
use mirno_contracts::{Cell, Dialect, ErrorCode, TableRef};
use mirno_drivers::{
    ChangeRequest, ChangeSet, ChangeWriter, CommitOutcome, Compared, Credentials, DeniedColumn,
    DriverError, Endpoint, NotApplied, ReadScope, Resolved, RowState, ServerIdentity, WriteLimits,
    finish_interrupted_write, open_writer,
};
use rusqlite::Connection;
use std::{
    io::Write,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};
use tempfile::TempDir;

const LIMITS: WriteLimits = WriteLimits {
    lock: Duration::from_millis(200),
    write: Duration::from_secs(5),
    commit: Duration::from_secs(5),
};
const VALUE_MAX: usize = 100;

struct Db {
    _dir: TempDir,
    path: PathBuf,
}

const SCHEMA: &str = "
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

fn db() -> Db {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data.sqlite");
    Connection::open(&path)
        .unwrap()
        .execute_batch(SCHEMA)
        .unwrap();
    Db { _dir: dir, path }
}

fn sql(path: &Path, text: &str) {
    Connection::open(path).unwrap().execute_batch(text).unwrap();
}

/// Every row of a table as SQLite writes its values, so a lost bit shows.
fn dump(path: &Path, table: &str) -> Vec<String> {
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

fn request(text: &str) -> ChangeRequest {
    ChangeRequest {
        statement: mirno_policy::read_change(Dialect::Sqlite, text).unwrap(),
        scope: ReadScope::default(),
        rows_max: 100,
        value_max_bytes: VALUE_MAX,
        timeout: Duration::from_secs(5),
    }
}

async fn resolve(path: &Path, text: &str) -> Result<Resolved, DriverError> {
    open(path).await.resolve_change(request(text)).await
}

async fn ready(path: &Path, text: &str) -> ChangeSet {
    match resolve(path, text).await.unwrap() {
        Resolved::Ready { set, .. } => *set,
        Resolved::Refused { reason } => panic!("{text}: {reason}"),
    }
}

async fn reason(path: &Path, text: &str) -> String {
    match resolve(path, text).await.unwrap() {
        Resolved::Refused { reason } => reason,
        Resolved::Ready { .. } => panic!("{text} was accepted"),
    }
}

async fn identity(path: &Path) -> ServerIdentity {
    open(path).await.identity().clone()
}

fn endpoint(path: &Path) -> Endpoint {
    Endpoint::Sqlite {
        path: path.to_path_buf(),
    }
}

async fn writer(path: &Path, set: &ChangeSet) -> Box<dyn ChangeWriter> {
    open_writer(
        &endpoint(path),
        &Credentials::default(),
        &identity(path).await,
        set.clone(),
        LIMITS,
    )
    .await
    .unwrap()
}

async fn write(path: &Path, set: &ChangeSet) -> Result<CommitOutcome, NotApplied> {
    let mut writer = writer(path, set).await;
    writer.apply().await?;
    Ok(writer.commit().await)
}

const DISABLE: &str = "UPDATE accounts SET status = 'inactive', seats = seats + 1 \
                       WHERE id IN (104, 118, 203)";

#[tokio::test]
async fn a_preview_names_every_row_with_its_old_and_new_values_and_changes_nothing() {
    let db = db();
    let before = dump(&db.path, "accounts");
    let set = ready(&db.path, DISABLE).await;
    assert_eq!(
        set.table,
        TableRef {
            schema: "main".into(),
            name: "accounts".into()
        }
    );
    assert_eq!(set.key_columns, ["id"]);
    assert_eq!(set.changed_columns, ["status", "seats"]);
    let shown: Vec<_> = set
        .rows
        .iter()
        .map(|row| {
            (
                row.key[0].cell(),
                row.before.iter().map(|v| v.cell()).collect::<Vec<_>>(),
                row.after.iter().map(|v| v.cell()).collect::<Vec<_>>(),
            )
        })
        .collect();
    let row = |id, seats| {
        (
            Cell::int(id),
            vec![Cell::text("active"), Cell::int(seats)],
            vec![Cell::text("inactive"), Cell::int(seats + 1)],
        )
    };
    assert_eq!(shown, [row(104, 3), row(118, 5), row(203, 8)]);
    assert_eq!(
        set.sql,
        "UPDATE \"main\".\"accounts\" SET \"status\" = ?1, \"seats\" = ?2 WHERE \"id\" = ?3"
    );
    assert_eq!(dump(&db.path, "accounts"), before);
}

#[tokio::test]
async fn a_change_and_its_way_back_leave_the_exact_original_values() {
    for (table, text) in [
        ("accounts", DISABLE),
        (
            "accounts",
            "UPDATE accounts SET score = score / 3, note = upper(note) || name",
        ),
        (
            "accounts",
            "UPDATE accounts SET note = NULL, seats = NULL WHERE id = 118",
        ),
        (
            "members",
            "UPDATE members SET role = 'guest' WHERE account = 'Ana'",
        ),
        ("exact", "UPDATE exact SET n = 7, a = 3"),
        ("loose", "UPDATE loose SET v = '5' WHERE k = 'a'"),
    ] {
        let db = db();
        let original = dump(&db.path, table);
        let set = ready(&db.path, text).await;
        assert_eq!(
            write(&db.path, &set).await,
            Ok(CommitOutcome::Committed),
            "{text}"
        );
        let changed = dump(&db.path, table);
        assert_ne!(changed, original, "{text}");
        // What is written down for a revert survives being written down.
        let kept = serde_json::to_string(&set.inverse()).unwrap();
        let back: ChangeSet = serde_json::from_str(&kept).unwrap();
        assert_eq!(
            write(&db.path, &back).await,
            Ok(CommitOutcome::Committed),
            "{text}"
        );
        assert_eq!(dump(&db.path, table), original, "{text}");
    }
}

/// The new values are what the columns will hold, not what the text says.
#[tokio::test]
async fn a_preview_shows_values_as_the_column_stores_them() {
    let db = db();
    let set = ready(
        &db.path,
        "UPDATE accounts SET seats = '12', score = 4, note = 7 WHERE id = 104",
    )
    .await;
    let after: Vec<Cell> = set.rows[0].after.iter().map(|v| v.cell()).collect();
    assert_eq!(
        after,
        [
            Cell::int(12),
            Cell::Float { v: "4.0".into() },
            Cell::text("7")
        ]
    );
    assert_eq!(write(&db.path, &set).await, Ok(CommitOutcome::Committed));
}

#[tokio::test]
async fn rows_that_have_the_new_values_already_are_left_out_and_counted() {
    let db = db();
    let resolved = resolve(&db.path, "UPDATE accounts SET status = 'inactive'")
        .await
        .unwrap();
    let Resolved::Ready { set, unchanged, .. } = resolved else {
        panic!("refused")
    };
    assert_eq!((set.rows.len(), unchanged), (3, 1));
    let text = "UPDATE accounts SET status = 'inactive' WHERE id = 300";
    assert!(reason(&db.path, text).await.contains("already"));
}

#[tokio::test]
async fn what_cannot_be_undone_or_shown_is_refused_with_a_reason() {
    let db = db();
    let long = format!(
        "UPDATE accounts SET note = '{}' WHERE id = 104",
        "x".repeat(VALUE_MAX + 1)
    );
    for (text, part) in [
        ("UPDATE keyless SET a = 'y'", "no primary key"),
        ("UPDATE watched SET v = 'y'", "trigger"),
        ("UPDATE computed SET v = 3", "generated column"),
        ("UPDATE active SET status = 'inactive'", "is a view"),
        ("UPDATE places SET x0 = 1", "virtual table"),
        ("UPDATE accounts SET id = 1 WHERE id = 104", "primary key"),
        (
            "UPDATE accounts SET name = 'Eva' WHERE id = 300",
            "members refers to name",
        ),
        (
            "UPDATE accounts SET picture = NULL WHERE id = 104",
            "binary",
        ),
        ("UPDATE accounts SET note = x'01' WHERE id = 104", "binary"),
        (long.as_str(), "longer than"),
        ("UPDATE accounts SET missing = 1", "does not have"),
        ("UPDATE absent SET a = 1", "not found"),
        ("UPDATE other.accounts SET seats = 1", "main database"),
        (
            "UPDATE accounts SET seats = 1 WHERE id = 999",
            "No row matches",
        ),
        ("UPDATE many SET v = v + 1000", "more than 100 rows"),
        (
            "UPDATE loose SET v = 9 WHERE k IS NULL",
            "key that is missing",
        ),
    ] {
        let found = reason(&db.path, text).await;
        assert!(found.contains(part), "{text}: {found}");
    }
    // One row fewer is allowed.
    assert_eq!(
        ready(&db.path, "UPDATE many SET v = v + 1000 WHERE id > 1")
            .await
            .rows
            .len(),
        100
    );
}

/// An aggregate is an error in an UPDATE. It must not turn into one row of a preview.
#[tokio::test]
async fn a_value_an_update_could_not_use_is_an_error() {
    let db = db();
    for text in [
        "UPDATE accounts SET seats = count(*)",
        "UPDATE accounts SET seats = (SELECT max(accounts.seats) FROM members)",
        "UPDATE accounts SET seats = row_number() OVER ()",
        "UPDATE accounts SET seats = no_such_column",
    ] {
        let error = resolve(&db.path, text).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::DatabaseError, "{text}: {error}");
    }
}

#[tokio::test]
async fn conditions_and_values_cannot_read_a_denied_column() {
    let db = db();
    for text in [
        "UPDATE accounts SET note = code",
        "UPDATE accounts SET seats = 1 WHERE code LIKE 'S-1%'",
        "UPDATE accounts SET note = (SELECT max(a.code) FROM accounts a)",
    ] {
        let mut wanted = request(text);
        wanted.scope.denied_columns = vec![DeniedColumn {
            table: None,
            column: "code".into(),
        }];
        let error = open(&db.path)
            .await
            .resolve_change(wanted)
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::PermissionDenied, "{text}");
    }
}

#[tokio::test]
async fn one_row_that_changed_since_the_review_stops_all_of_them() {
    for (edit, changed) in [
        (
            "UPDATE accounts SET seats = 6 WHERE id = 118",
            &["seats"][..],
        ),
        // Another column than the ones the change sets.
        (
            "UPDATE accounts SET code = 'S-119' WHERE id = 118",
            &["code"],
        ),
        (
            "UPDATE accounts SET picture = x'02' WHERE id = 118",
            &["picture"],
        ),
        (
            "PRAGMA foreign_keys = OFF; DELETE FROM accounts WHERE id = 118",
            &[],
        ),
    ] {
        let db = db();
        let set = ready(&db.path, DISABLE).await;
        sql(&db.path, edit);
        let after_edit = dump(&db.path, "accounts");
        let Err(NotApplied::Conflict(rows)) = write(&db.path, &set).await else {
            panic!("{edit}: no conflict")
        };
        let states: Vec<RowState> = rows.iter().map(|row| row.state).collect();
        assert_eq!(
            states,
            [RowState::Before, RowState::Other, RowState::Before],
            "{edit}"
        );
        assert_eq!(rows[1].changed, changed, "{edit}");
        assert!(rows[0].changed.is_empty(), "{edit}");
        assert_eq!(dump(&db.path, "accounts"), after_edit, "{edit}");
    }
}

#[tokio::test]
async fn an_edit_of_another_row_stays_and_is_no_conflict() {
    let db = db();
    let set = ready(&db.path, DISABLE).await;
    sql(&db.path, "UPDATE accounts SET note = 'mine' WHERE id = 300");
    assert_eq!(write(&db.path, &set).await, Ok(CommitOutcome::Committed));
    assert!(dump(&db.path, "accounts")[3].contains("'mine'"));
}

#[tokio::test]
async fn a_table_that_changed_since_the_review_is_not_written() {
    for edit in [
        "ALTER TABLE accounts ADD COLUMN extra TEXT",
        "CREATE TRIGGER t AFTER UPDATE ON accounts BEGIN DELETE FROM keyless; END",
        "CREATE TABLE other (s TEXT REFERENCES accounts (status))",
        "PRAGMA foreign_keys = OFF; DROP TABLE accounts",
    ] {
        let db = db();
        let set = ready(&db.path, DISABLE).await;
        sql(&db.path, edit);
        assert_eq!(
            write(&db.path, &set).await,
            Err(NotApplied::TableChanged),
            "{edit}"
        );
        let compared = open(&db.path)
            .await
            .compare_change(set, VALUE_MAX, Duration::from_secs(5))
            .await
            .unwrap();
        assert_eq!(compared, Compared::TableChanged, "{edit}");
    }
}

#[tokio::test]
async fn an_unrelated_change_of_the_schema_is_no_obstacle() {
    let db = db();
    let set = ready(&db.path, DISABLE).await;
    sql(
        &db.path,
        "CREATE TABLE other (a); CREATE INDEX i ON accounts (seats)",
    );
    assert_eq!(write(&db.path, &set).await, Ok(CommitOutcome::Committed));
}

#[tokio::test]
async fn a_rule_of_the_table_undoes_every_row() {
    let cases = [
        (
            "UPDATE accounts SET status = 'gone' WHERE id IN (104, 118)",
            "accounts",
            "CHECK",
        ),
        (
            "UPDATE accounts SET status = NULL WHERE id = 104",
            "accounts",
            "NOT NULL",
        ),
    ];
    for (text, table, rule) in cases {
        let db = db();
        let before = dump(&db.path, table);
        let set = ready(&db.path, text).await;
        let Err(NotApplied::Failed(error)) = write(&db.path, &set).await else {
            panic!("{text}")
        };
        assert!(error.message.contains(rule), "{text}: {error}");
        assert!(!error.message.contains("gone"), "{error}");
        assert_eq!(dump(&db.path, table), before);
    }
    let db = db();
    sql(
        &db.path,
        "CREATE TABLE child (id INTEGER PRIMARY KEY, a INTEGER REFERENCES accounts (id), \
           b INTEGER REFERENCES accounts (id) DEFERRABLE INITIALLY DEFERRED, u TEXT UNIQUE); \
         INSERT INTO child VALUES (1, 104, 104, 'x'), (2, 104, 104, 'y')",
    );
    let before = dump(&db.path, "child");
    for (text, rule) in [
        ("UPDATE child SET a = 999", "FOREIGN KEY"),
        ("UPDATE child SET u = 'z'", "UNIQUE"),
    ] {
        let set = ready(&db.path, text).await;
        let Err(NotApplied::Failed(error)) = write(&db.path, &set).await else {
            panic!("{text}")
        };
        assert!(error.message.contains(rule), "{text}: {error}");
        assert_eq!(dump(&db.path, "child"), before);
    }
    // This rule is only checked at the commit, and the answer is still certain.
    let set = ready(&db.path, "UPDATE child SET b = 999").await;
    let Ok(CommitOutcome::NotCommitted(error)) = write(&db.path, &set).await else {
        panic!("a deferred rule was not checked")
    };
    assert!(error.message.contains("FOREIGN KEY"), "{error}");
    assert_eq!(dump(&db.path, "child"), before);
}

#[tokio::test]
async fn a_writer_that_is_dropped_before_the_commit_leaves_nothing() {
    let db = db();
    let before = dump(&db.path, "accounts");
    let set = ready(&db.path, DISABLE).await;
    let mut writer = writer(&db.path, &set).await;
    writer.apply().await.unwrap();
    // Nobody sees it, and nobody else can write meanwhile.
    assert_eq!(dump(&db.path, "accounts"), before);
    let other = Connection::open(&db.path).unwrap();
    other.busy_timeout(Duration::ZERO).unwrap();
    assert!(other.execute("UPDATE accounts SET seats = 0", []).is_err());
    drop(writer);
    other.busy_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(dump(&db.path, "accounts"), before);
    other.execute("UPDATE accounts SET seats = 0", []).unwrap();
}

#[tokio::test]
async fn a_commit_without_a_verified_change_does_nothing() {
    let db = db();
    let before = dump(&db.path, "accounts");
    let set = ready(&db.path, DISABLE).await;
    let outcome = writer(&db.path, &set).await.commit().await;
    assert!(matches!(outcome, CommitOutcome::NotCommitted(_)));
    let mut twice = writer(&db.path, &set).await;
    twice.apply().await.unwrap();
    assert!(twice.apply().await.is_err());
    let outcome = twice.commit().await;
    assert!(matches!(outcome, CommitOutcome::NotCommitted(_)));
    assert_eq!(dump(&db.path, "accounts"), before);
}

#[tokio::test]
async fn a_change_is_applied_once() {
    let db = db();
    let set = ready(&db.path, DISABLE).await;
    assert_eq!(write(&db.path, &set).await, Ok(CommitOutcome::Committed));
    let after = dump(&db.path, "accounts");
    let Err(NotApplied::Conflict(rows)) = write(&db.path, &set).await else {
        panic!("applied twice")
    };
    assert!(rows.iter().all(|row| row.state == RowState::After));
    assert_eq!(dump(&db.path, "accounts"), after);
}

/// A statement that was changed after the review is not run, whatever it would do.
#[tokio::test]
async fn a_statement_that_was_changed_after_the_review_is_not_run() {
    let db = db();
    let before = dump(&db.path, "accounts");
    let mut set = ready(&db.path, DISABLE).await;
    set.sql.push_str(" OR 1 = 1");
    assert_eq!(write(&db.path, &set).await, Err(NotApplied::TableChanged));
    assert_eq!(dump(&db.path, "accounts"), before);
}

#[tokio::test]
async fn a_file_somebody_else_is_writing_to_is_waited_for_and_then_given_up() {
    let db = db();
    let set = ready(&db.path, DISABLE).await;
    let other = Connection::open(&db.path).unwrap();
    other.execute_batch("BEGIN IMMEDIATE").unwrap();
    let Err(NotApplied::Failed(error)) = write(&db.path, &set).await else {
        panic!("wrote beside another writer")
    };
    assert!(error.message.contains("locked"), "{error}");
    other.execute_batch("ROLLBACK").unwrap();
    // A reader that does not let go stops the commit. It is known not to have happened.
    let before = dump(&db.path, "accounts");
    let mut writer = writer(&db.path, &set).await;
    writer.apply().await.unwrap();
    other
        .execute_batch("BEGIN; SELECT count(*) FROM accounts")
        .unwrap();
    let outcome = writer.commit().await;
    assert!(
        matches!(outcome, CommitOutcome::NotCommitted(_)),
        "{outcome:?}"
    );
    other.execute_batch("ROLLBACK").unwrap();
    assert_eq!(dump(&db.path, "accounts"), before);
}

/// Looking at the identity of the file from another session must not let go of the writer's lock.
#[tokio::test]
async fn other_sessions_of_this_process_do_not_break_the_lock_of_a_writer() {
    let db = db();
    let set = ready(&db.path, DISABLE).await;
    let mut reader = open(&db.path).await;
    let mut writer = writer(&db.path, &set).await;
    writer.apply().await.unwrap();
    reader.verify_identity().await.unwrap();
    drop(open(&db.path).await);
    // Another process, because locks of one process do not stop itself.
    let output = Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "child_writes", "--nocapture"])
        .env("MIRNO_CHILD_DB", &db.path)
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&output.stderr).into_owned()
        + &String::from_utf8_lossy(&output.stdout);
    assert!(!output.status.success(), "another process could write");
    assert!(said.contains("DatabaseBusy"), "{said}");
    assert_eq!(writer.commit().await, CommitOutcome::Committed);
}

#[test]
fn child_writes() {
    let Some(path) = std::env::var_os("MIRNO_CHILD_DB") else {
        return;
    };
    let db = Connection::open(path).unwrap();
    db.busy_timeout(Duration::ZERO).unwrap();
    db.execute("UPDATE accounts SET seats = 0", []).unwrap();
}

#[tokio::test]
async fn another_file_in_the_place_of_the_reviewed_one_is_not_written() {
    let one = db();
    let two = db();
    let set = ready(&one.path, DISABLE).await;
    let reviewed = identity(&one.path).await;
    std::fs::rename(&two.path, &one.path).unwrap();
    let error = open_writer(
        &endpoint(&one.path),
        &Credentials::default(),
        &reviewed,
        set,
        LIMITS,
    )
    .await
    .err()
    .unwrap();
    assert_eq!(error.code, ErrorCode::IdentityMismatch);
}

#[tokio::test]
async fn a_file_replaced_while_the_writer_is_open_is_not_committed() {
    let one = db();
    let two = db();
    let set = ready(&one.path, DISABLE).await;
    let mut writer = writer(&one.path, &set).await;
    std::fs::rename(&two.path, &one.path).unwrap();
    let Err(NotApplied::Failed(error)) = writer.apply().await else {
        panic!("wrote to a file nobody sees")
    };
    assert_eq!(error.code, ErrorCode::IdentityMismatch);
}

#[tokio::test]
async fn a_file_replaced_between_the_update_and_the_commit_is_not_committed() {
    let one = db();
    let two = db();
    let set = ready(&one.path, DISABLE).await;
    let mut writer = writer(&one.path, &set).await;
    writer.apply().await.unwrap();
    std::fs::rename(&two.path, &one.path).unwrap();
    let CommitOutcome::NotCommitted(error) = writer.commit().await else {
        panic!("committed to a file nobody sees")
    };
    assert_eq!(error.code, ErrorCode::IdentityMismatch);
}

/// A reader keeps the commit waiting for longer than Mirno waits for its answer.
#[tokio::test]
async fn a_commit_that_takes_too_long_still_gives_its_answer_later() {
    let db = db();
    let set = ready(&db.path, DISABLE).await;
    let limits = WriteLimits {
        lock: Duration::from_secs(30),
        commit: Duration::from_millis(50),
        ..LIMITS
    };
    let reviewed = identity(&db.path).await;
    let mut writer = open_writer(
        &endpoint(&db.path),
        &Credentials::default(),
        &reviewed,
        set.clone(),
        limits,
    )
    .await
    .unwrap();
    writer.apply().await.unwrap();
    let reader = Connection::open(&db.path).unwrap();
    reader
        .execute_batch("BEGIN; SELECT count(*) FROM accounts;")
        .unwrap();
    assert_eq!(writer.commit().await, CommitOutcome::Unanswered);
    reader.execute_batch("ROLLBACK").unwrap();
    assert_eq!(writer.last_answer().await, CommitOutcome::Committed);
}

#[cfg(unix)]
#[tokio::test]
async fn a_file_that_cannot_be_written_says_so_before_and_after_the_review() {
    use std::os::unix::fs::PermissionsExt;
    let db = db();
    assert!(open(&db.path).await.capabilities().recovery.is_available());
    let set = ready(&db.path, DISABLE).await;
    let reviewed = identity(&db.path).await;
    std::fs::set_permissions(&db.path, std::fs::Permissions::from_mode(0o444)).unwrap();
    assert!(!open(&db.path).await.capabilities().recovery.is_available());
    let error = open_writer(
        &endpoint(&db.path),
        &Credentials::default(),
        &reviewed,
        set,
        LIMITS,
    )
    .await
    .err()
    .unwrap();
    assert!(error.message.contains("cannot be written"), "{error}");
}

#[tokio::test]
async fn comparing_says_which_rows_hold_which_values() {
    let db = db();
    let set = ready(&db.path, DISABLE).await;
    sql(
        &db.path,
        "UPDATE accounts SET status = 'inactive', seats = 4 WHERE id = 104; \
         UPDATE accounts SET seats = 77 WHERE id = 118",
    );
    let compared = open(&db.path)
        .await
        .compare_change(set, VALUE_MAX, Duration::from_secs(5))
        .await
        .unwrap();
    let Compared::Rows(rows) = compared else {
        panic!("the table did not change")
    };
    let states: Vec<RowState> = rows.iter().map(|row| row.state).collect();
    assert_eq!(states, [RowState::After, RowState::Other, RowState::Before]);
    assert_eq!(
        rows[1].values,
        Some(vec![Cell::text("active"), Cell::int(77)])
    );
}

/// Runs in a process of its own, which `killed_at` starts and which never ends by itself.
#[tokio::test]
async fn child_applies_and_waits() {
    let Some(path) = std::env::var_os("MIRNO_CHILD_APPLIES").map(PathBuf::from) else {
        return;
    };
    let set = ready(&path, "UPDATE many SET v = v + 1000 WHERE id > 1").await;
    let mut writer = writer(&path, &set).await;
    writer.apply().await.unwrap();
    if std::env::var_os("MIRNO_CHILD_COMMITS").is_some() {
        assert_eq!(writer.commit().await, CommitOutcome::Committed);
        std::process::abort();
    }
    writeln!(std::io::stdout(), "APPLIED").unwrap();
    // The writer, and its lock, live until the process is killed.
    std::future::pending::<()>().await;
}

fn child(path: &Path) -> Command {
    let mut command = Command::new(std::env::current_exe().unwrap());
    command
        .args(["--exact", "child_applies_and_waits", "--nocapture"])
        .env("MIRNO_CHILD_APPLIES", path);
    command
}

#[tokio::test]
async fn a_process_killed_before_the_commit_leaves_the_old_values() {
    use std::io::{BufRead, BufReader};
    for mode in ["DELETE", "WAL"] {
        let db = db();
        sql(&db.path, &format!("PRAGMA journal_mode = {mode}"));
        let before = dump(&db.path, "many");
        let mut running = child(&db.path)
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        let applied = BufReader::new(running.stdout.take().unwrap())
            .lines()
            .map_while(Result::ok)
            .any(|line| line.contains("APPLIED"));
        assert!(applied, "{mode}");
        running.kill().unwrap();
        running.wait().unwrap();
        assert_eq!(dump(&db.path, "many"), before, "{mode}");
        sql(&db.path, "UPDATE many SET v = 0 WHERE id = 1");
    }
}

#[tokio::test]
async fn a_process_that_dies_right_after_the_commit_leaves_the_new_values() {
    for mode in ["DELETE", "WAL"] {
        let db = db();
        sql(&db.path, &format!("PRAGMA journal_mode = {mode}"));
        let set = ready(&db.path, "UPDATE many SET v = v + 1000 WHERE id > 1").await;
        let status = child(&db.path)
            .env("MIRNO_CHILD_COMMITS", "1")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap();
        assert!(!status.success(), "{mode}");
        let compared = open(&db.path)
            .await
            .compare_change(set, VALUE_MAX, Duration::from_secs(5))
            .await
            .unwrap();
        let Compared::Rows(rows) = compared else {
            panic!("{mode}")
        };
        assert!(
            rows.iter().all(|row| row.state == RowState::After),
            "{mode}"
        );
    }
}

/// A file whose write stopped halfway through the commit. Its old pages are in the journal, and a
/// connection that only reads may not put them back.
#[tokio::test]
async fn a_write_that_stopped_in_the_middle_of_a_commit_is_finished_on_request() {
    let db = db();
    let before = dump(&db.path, "many");
    let half = db.path.with_file_name("half.sqlite");
    let journal = |path: &Path| PathBuf::from(format!("{}-journal", path.display()));
    {
        let writing = Connection::open(&db.path).unwrap();
        writing
            .execute_batch(
                "PRAGMA cache_size = 1; PRAGMA cache_spill = 1; BEGIN IMMEDIATE; \
                 UPDATE many SET v = v + 1000; \
                 CREATE TABLE filler (a); \
                 INSERT INTO filler SELECT randomblob(3000) FROM many;",
            )
            .unwrap();
        // As the disk is at this moment, which is what a crash would leave.
        std::fs::copy(&db.path, &half).unwrap();
        std::fs::copy(journal(&db.path), journal(&half)).unwrap();
        writing.execute_batch("ROLLBACK").unwrap();
    }
    let error = try_open(&half)
        .await
        .err()
        .expect("a half-done write is not read");
    assert!(error.message.contains("middle of a write"), "{error}");
    finish_interrupted_write(&endpoint(&half)).await.unwrap();
    drop(open(&half).await);
    assert_eq!(dump(&half, "many"), before);
}

#[tokio::test]
async fn finishing_an_interrupted_write_changes_nothing_when_there_is_none() {
    let db = db();
    let before = std::fs::read(&db.path).unwrap();
    finish_interrupted_write(&endpoint(&db.path)).await.unwrap();
    assert_eq!(std::fs::read(&db.path).unwrap(), before);
}
