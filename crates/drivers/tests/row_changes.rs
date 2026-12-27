#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]
//! Rows that a reviewed change adds to a SQLite table or deletes from it, and how each is undone.

mod common;
mod file_changes;

use file_changes::{
    Db, LIMITS, VALUE_MAX, db, dump, endpoint, identity, ready, reason, sql, write, writer,
};
use mirno_contracts::{Cell, ChangeAction, ErrorCode};
use mirno_drivers::{
    ChangeSet, CommitOutcome, Compared, Credentials, NotApplied, RowState, StoredValue,
    WriteRights, open_writer,
};
use std::{path::Path, time::Duration};

/// Applies and commits `text`, and gives the change as it was made.
async fn made(path: &Path, text: &str) -> ChangeSet {
    let set = ready(path, text).await;
    let mut writer = writer(path, &set).await;
    let made = match writer.apply().await {
        Ok(made) => made,
        Err(why) => panic!("{text}: {why:?}"),
    };
    assert_eq!(writer.commit().await, CommitOutcome::Committed, "{text}");
    made
}

/// What takes `set` back, after it was written down and read again.
fn way_back(set: &ChangeSet) -> ChangeSet {
    let kept = serde_json::to_string(&set.inverse()).unwrap();
    serde_json::from_str(&kept).unwrap()
}

async fn failure(path: &Path, set: &ChangeSet) -> String {
    match write(path, set).await {
        Err(NotApplied::Failed(error)) => error.message,
        other => panic!("{}: {other:?}", set.sql),
    }
}

async fn states(path: &Path, set: &ChangeSet) -> Vec<RowState> {
    let compared = common::open(path)
        .await
        .compare_change(set.clone(), VALUE_MAX, Duration::from_secs(5))
        .await
        .unwrap();
    match compared {
        Compared::Rows(rows) => rows.iter().map(|row| row.state).collect(),
        Compared::TableChanged => panic!("the table changed"),
    }
}

fn cells(values: &[StoredValue]) -> Vec<Cell> {
    values.iter().map(StoredValue::cell).collect()
}

const FILLED: &str = "CREATE TABLE filled (id INTEGER PRIMARY KEY AUTOINCREMENT, name TEXT, \
     made TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP, token TEXT DEFAULT (hex(randomblob(8))), \
     seats INTEGER DEFAULT 3, note TEXT); \
     INSERT INTO filled (id, name) VALUES (7, 'first'); DELETE FROM filled;";

fn filled() -> Db {
    let db = db();
    sql(&db.path, FILLED);
    db
}

#[tokio::test]
async fn deleted_rows_come_back_exactly_as_they_were() {
    for (table, text, count) in [
        ("accounts", "DELETE FROM accounts WHERE id IN (203, 300)", 2),
        ("members", "DELETE FROM members WHERE account = 'Ana'", 2),
        ("members", "DELETE FROM members", 3),
        ("exact", "DELETE FROM exact WHERE id = 1", 1),
        ("loose", "DELETE FROM loose WHERE k = 'a'", 1),
        ("many", "DELETE FROM many WHERE id <= 100", 100),
    ] {
        let db = db();
        let original = dump(&db.path, table);
        let set = ready(&db.path, text).await;
        assert_eq!(set.action, ChangeAction::Delete);
        assert_eq!(set.rows.len(), count, "{text}");
        assert!(set.rows.iter().all(|row| row.after.is_empty()));
        assert_eq!(dump(&db.path, table), original, "a preview wrote: {text}");

        let made = made(&db.path, text).await;
        assert_eq!(made, set);
        assert_eq!(dump(&db.path, table).len(), original.len() - count);
        assert!(
            states(&db.path, &made)
                .await
                .iter()
                .all(|state| *state == RowState::After)
        );

        let back = way_back(&made);
        assert_eq!(back.action, ChangeAction::Insert);
        assert_eq!(write(&db.path, &back).await, Ok(CommitOutcome::Committed));
        assert_eq!(dump(&db.path, table), original, "{text}");
        assert!(
            states(&db.path, &made)
                .await
                .iter()
                .all(|state| *state == RowState::Before)
        );
    }
}

#[tokio::test]
async fn an_added_row_is_known_with_everything_the_database_filled_in() {
    let db = filled();
    let set = ready(
        &db.path,
        "INSERT INTO filled (name) VALUES ('Ana'), ('Bor')",
    )
    .await;
    assert_eq!(set.action, ChangeAction::Insert);
    assert_eq!(set.filled_in, ["id", "made", "token", "seats"]);
    assert_eq!(
        set.changed_columns,
        ["name", "made", "token", "seats", "note"]
    );
    assert!(dump(&db.path, "filled").is_empty(), "a preview wrote");

    let made = made(
        &db.path,
        "INSERT INTO filled (name) VALUES ('Ana'), ('Bor')",
    )
    .await;
    assert!(made.filled_in.is_empty());
    // The number after the last one that was ever used.
    assert_eq!(cells(&made.rows[0].key), [Cell::int(8)]);
    assert_eq!(cells(&made.rows[1].key), [Cell::int(9)]);
    let after = cells(&made.rows[0].after);
    assert_eq!((&after[0], &after[3]), (&Cell::text("Ana"), &Cell::int(3)));
    assert_eq!(after[4], Cell::Null);
    assert!(
        made.rows[0].after[1..3]
            .iter()
            .all(|v| *v != StoredValue::Null)
    );
    assert_ne!(made.rows[0].after[2], made.rows[1].after[2]);
    assert_eq!(states(&db.path, &made).await, [RowState::After; 2]);

    let whole = dump(&db.path, "filled");
    let back = way_back(&made);
    assert_eq!(write(&db.path, &back).await, Ok(CommitOutcome::Committed));
    assert!(dump(&db.path, "filled").is_empty());
    // Taking the way back back puts the same rows there, not new ones like them.
    assert_eq!(
        write(&db.path, &way_back(&back)).await,
        Ok(CommitOutcome::Committed)
    );
    assert_eq!(dump(&db.path, "filled"), whole);
}

#[tokio::test]
async fn a_hundred_rows_are_added_in_one_change() {
    let db = db();
    let rows: Vec<String> = (0..100).map(|n| format!("({n})")).collect();
    let made = made(
        &db.path,
        &format!("INSERT INTO many (v) VALUES {}", rows.join(", ")),
    )
    .await;
    let last = &made.rows[99];
    assert_eq!(
        (cells(&last.key), cells(&last.after)),
        (vec![Cell::int(201)], vec![Cell::int(99)])
    );
    write(&db.path, &way_back(&made)).await.unwrap();
    assert_eq!(dump(&db.path, "many").len(), 101);
}

#[tokio::test]
async fn an_added_row_with_a_key_of_its_own_holds_what_the_columns_make_of_it() {
    let db = db();
    let text = "INSERT INTO accounts (id, name, status, seats, score) \
                VALUES (500, 'Eva', 'active', '12', 3)";
    let made = made(&db.path, text).await;
    let after = cells(&made.rows[0].after);
    assert_eq!(cells(&made.rows[0].key), [Cell::int(500)]);
    assert_eq!(after[2], Cell::int(12));
    assert_eq!(made.rows[0].after[3], StoredValue::Real(3.0f64.to_bits()));
    let original = dump(&db.path, "members");
    let text = "INSERT INTO members VALUES (9, 'Eva', NULL)";
    assert!(mirno_policy::read_change(mirno_contracts::Dialect::Sqlite, text).is_err());
    let member = self::made(
        &db.path,
        "INSERT INTO members (team, account) VALUES (9, 'Eva')",
    )
    .await;
    // Another row refers to the new one by now, so it cannot be taken back first.
    let reason = failure(&db.path, &way_back(&made)).await;
    assert!(reason.contains("members refer to a row"), "{reason}");
    write(&db.path, &way_back(&member)).await.unwrap();
    assert_eq!(dump(&db.path, "members"), original);
    write(&db.path, &way_back(&made)).await.unwrap();
    assert_eq!(dump(&db.path, "accounts").len(), 4);
}

#[tokio::test]
async fn rows_that_cannot_be_added_are_refused_before_a_review() {
    let db = filled();
    sql(
        &db.path,
        "CREATE TABLE coded (code TEXT PRIMARY KEY NOT NULL, v INTEGER); \
         CREATE TABLE coded_by_default (code TEXT PRIMARY KEY NOT NULL DEFAULT 'x', v INTEGER);",
    );
    for (text, why) in [
        (
            "INSERT INTO accounts (id, name, status) VALUES (104, 'x', 'active')",
            "with this key exists already",
        ),
        (
            "INSERT INTO accounts (name) VALUES ('x')",
            "status needs a value",
        ),
        (
            "INSERT INTO accounts (name, status) VALUES (NULL, 'active')",
            "NOT NULL",
        ),
        (
            "INSERT INTO accounts (id, name, status) VALUES (NULL, 'x', 'active')",
            "key",
        ),
        (
            "INSERT INTO accounts (id, name, status) VALUES ('a', 'x', 'active')",
            "type",
        ),
        (
            "INSERT INTO accounts (name, status, note) VALUES ('x', 'active', x'00')",
            "binary",
        ),
        ("INSERT INTO coded (v) VALUES (1)", "code needs a value"),
        ("INSERT INTO accounts (nothing) VALUES (1)", "column"),
        ("INSERT INTO keyless (a) VALUES ('x')", "primary key"),
        ("INSERT INTO watched (v) VALUES ('x')", "trigger"),
        ("INSERT INTO computed (v) VALUES (1)", ""),
        (
            "INSERT INTO active (id, name, status) VALUES (1, 'x', 'active')",
            "",
        ),
    ] {
        let given = reason(&db.path, text).await;
        assert!(given.contains(why), "{text}: {given}");
    }
    let made = made(&db.path, "INSERT INTO coded_by_default (v) VALUES (1)").await;
    assert_eq!(cells(&made.rows[0].key), [Cell::text("x")]);
}

#[tokio::test]
async fn rows_that_could_not_be_put_back_or_would_take_others_along_are_not_deleted() {
    let db = db();
    sql(
        &db.path,
        "CREATE TABLE seats (id INTEGER PRIMARY KEY, account INTEGER \
           REFERENCES accounts ON DELETE CASCADE); INSERT INTO seats VALUES (1, 300);",
    );
    let before = (dump(&db.path, "accounts"), dump(&db.path, "seats"));
    for (text, why) in [
        (
            "DELETE FROM accounts WHERE id = 118",
            "Rows of members refer",
        ),
        ("DELETE FROM accounts WHERE id = 300", "Rows of seats refer"),
        ("DELETE FROM loose WHERE k = 'b'", "could not be put back"),
        ("DELETE FROM loose WHERE k IS NULL", "key"),
        ("DELETE FROM keyless", "primary key"),
        ("DELETE FROM watched", "trigger"),
        ("DELETE FROM accounts WHERE id = 1", ""),
        ("DELETE FROM many", "100"),
    ] {
        let given = reason(&db.path, text).await;
        assert!(given.contains(why), "{text}: {given}");
    }
    // One that comes after the review is seen by the writer.
    let set = ready(&db.path, "DELETE FROM accounts WHERE id = 203").await;
    sql(&db.path, "INSERT INTO seats VALUES (2, 203)");
    let given = failure(&db.path, &set).await;
    assert!(given.contains("Rows of seats refer"), "{given}");
    sql(&db.path, "DELETE FROM seats WHERE id = 2");
    assert_eq!(
        (dump(&db.path, "accounts"), dump(&db.path, "seats")),
        before
    );
    // What the table says about other rows does not stand in the way when there are none.
    assert_eq!(write(&db.path, &set).await, Ok(CommitOutcome::Committed));
}

#[tokio::test]
async fn rows_that_refer_to_each_other_go_and_come_back_together() {
    let db = db();
    sql(
        &db.path,
        "CREATE TABLE staff (id INTEGER PRIMARY KEY, boss INTEGER REFERENCES staff (id) \
           ON DELETE SET NULL); INSERT INTO staff VALUES (1, 1), (2, 1), (3, 2), (4, 3);",
    );
    let original = dump(&db.path, "staff");
    let one = ready(&db.path, "DELETE FROM staff WHERE id = 1").await;
    assert!(
        failure(&db.path, &one)
            .await
            .contains("Rows of staff refer")
    );
    assert_eq!(dump(&db.path, "staff"), original);
    let all = made(&db.path, "DELETE FROM staff").await;
    assert!(dump(&db.path, "staff").is_empty());
    write(&db.path, &way_back(&all)).await.unwrap();
    assert_eq!(dump(&db.path, "staff"), original);
}

#[tokio::test]
async fn a_rule_of_the_table_undoes_every_added_row() {
    let db = db();
    sql(
        &db.path,
        "CREATE TABLE greedy (id INTEGER PRIMARY KEY, u TEXT UNIQUE ON CONFLICT REPLACE); \
         INSERT INTO greedy VALUES (1, 'x');",
    );
    for (table, text, why) in [
        (
            "accounts",
            "INSERT INTO accounts (name, status) VALUES ('new', 'active'), ('Ana', 'active')",
            "UNIQUE",
        ),
        (
            "accounts",
            "INSERT INTO accounts (name, status) VALUES ('new', 'gone')",
            "CHECK",
        ),
        (
            "members",
            "INSERT INTO members (team, account) VALUES (1, 'Nobody')",
            "FOREIGN KEY",
        ),
        // The table says that a new row replaces the old one. Nobody reviewed that.
        ("greedy", "INSERT INTO greedy (u) VALUES ('x')", "UNIQUE"),
    ] {
        let before = dump(&db.path, table);
        let set = ready(&db.path, text).await;
        let given = failure(&db.path, &set).await;
        assert!(given.contains(why), "{text}: {given}");
        assert!(
            !given.contains("gone") && !given.contains("Nobody"),
            "{given}"
        );
        assert_eq!(dump(&db.path, table), before);
    }
}

/// A table can say that a row that takes a unique value deletes the row that has it. `SQLite` does
/// not count such a row, so nothing after the write would notice.
#[tokio::test]
async fn an_update_never_replaces_a_row_that_nobody_reviewed() {
    let db = db();
    sql(
        &db.path,
        "CREATE TABLE greedy (id INTEGER PRIMARY KEY, u TEXT UNIQUE ON CONFLICT REPLACE); \
         INSERT INTO greedy VALUES (1, 'x'), (2, 'y');",
    );
    let before = dump(&db.path, "greedy");
    let set = ready(&db.path, "UPDATE greedy SET u = 'x' WHERE id = 2").await;
    let given = failure(&db.path, &set).await;
    assert!(given.contains("UNIQUE"), "{given}");
    assert_eq!(dump(&db.path, "greedy"), before);

    // The same on the way back: another row got the old value in the meantime.
    let changed = made(&db.path, "UPDATE greedy SET u = 'z' WHERE id = 2").await;
    sql(&db.path, "UPDATE greedy SET u = 'y' WHERE id = 1");
    let before = dump(&db.path, "greedy");
    let given = failure(&db.path, &way_back(&changed)).await;
    assert!(given.contains("UNIQUE"), "{given}");
    assert_eq!(dump(&db.path, "greedy"), before);
}

/// Ways back are kept for days, also over an update of Mirno.
#[tokio::test]
async fn a_way_back_from_before_updates_named_their_conflict_rule_still_works() {
    let db = db();
    sql(
        &db.path,
        "CREATE TABLE plain (id INTEGER PRIMARY KEY, u TEXT); INSERT INTO plain VALUES (1, 'x');",
    );
    let before = dump(&db.path, "plain");
    let changed = made(&db.path, "UPDATE plain SET u = 'y' WHERE id = 1").await;
    let mut old = way_back(&changed);
    old.sql = r#"UPDATE "main"."plain" SET "u" = ?1 WHERE "id" = ?2"#.to_owned();
    write(&db.path, &old).await.unwrap();
    assert_eq!(dump(&db.path, "plain"), before);
}

#[tokio::test]
async fn a_row_that_changed_since_is_neither_deleted_nor_taken_back() {
    let db = filled();
    let added = made(&db.path, "INSERT INTO filled (name) VALUES ('Ana')").await;
    let set = ready(&db.path, "DELETE FROM filled").await;
    sql(&db.path, "UPDATE filled SET note = 'mine'");
    for stale in [set, way_back(&added)] {
        let Err(NotApplied::Conflict(rows)) = write(&db.path, &stale).await else {
            panic!("a changed row was deleted")
        };
        assert_eq!(rows[0].state, RowState::Other);
        assert_eq!(rows[0].changed, ["note"]);
    }
    assert_eq!(dump(&db.path, "filled").len(), 1);

    let taken = ready(
        &db.path,
        "INSERT INTO accounts (id, name, status) VALUES (1, 'x', 'active')",
    )
    .await;
    sql(
        &db.path,
        "INSERT INTO accounts (id, name, status) VALUES (1, 'y', 'active')",
    );
    let Err(NotApplied::Conflict(_)) = write(&db.path, &taken).await else {
        panic!("a taken key was used")
    };
}

#[tokio::test]
async fn rows_are_added_and_deleted_only_with_the_right_to() {
    let db = db();
    for text in [
        "DELETE FROM many WHERE id = 1",
        "INSERT INTO many (v) VALUES (1)",
    ] {
        let set = ready(&db.path, text).await;
        let error = open_writer(
            &endpoint(&db.path),
            &Credentials::default(),
            &identity(&db.path).await,
            WriteRights::UpdateRows,
            set,
            LIMITS,
        )
        .await
        .err()
        .unwrap();
        assert_eq!(error.code, ErrorCode::CapabilityDisabled);
    }
}
