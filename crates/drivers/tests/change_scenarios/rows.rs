//! Rows that a change adds or deletes, and how each is undone.

use super::*;

/// Applies and commits `text`, and gives the change as it was made.
async fn made<E: Engine>(db: &E, text: &str) -> ChangeSet {
    let set = db.ready(text).await;
    let mut writer = db.writer(&set).await;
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

fn all(states: &[RowState], state: RowState) -> bool {
    states.iter().all(|found| *found == state)
}

pub async fn deleted_rows_come_back_exactly_as_they_were<E: Engine>() {
    let db = E::new().await;
    for (table, text, count) in [
        ("sorts", "DELETE FROM sorts", 1),
        ("members", "DELETE FROM members WHERE account = 'Ana'", 2),
        ("staff", "DELETE FROM staff", 4),
        ("many", "DELETE FROM many WHERE id <= 100", 100),
    ] {
        let original = db.dump(table).await;
        let set = db.ready(text).await;
        assert_eq!((set.action, set.rows.len()), (ChangeAction::Delete, count));
        assert_eq!(db.dump(table).await, original, "a preview wrote: {text}");

        let made = made(&db, text).await;
        assert_eq!(made, set);
        assert_ne!(db.dump(table).await, original);
        assert!(all(&db.states(&made).await, RowState::After), "{text}");

        let back = way_back(&made);
        assert_eq!(db.write(&back).await, CommitOutcome::Committed);
        assert_eq!(db.dump(table).await, original, "{text}");
        assert!(all(&db.states(&made).await, RowState::Before), "{text}");
    }
}

pub async fn an_added_row_is_known_with_everything_the_server_filled_in<E: Engine>() {
    let db = E::new().await;
    let empty = db.dump("filled").await;
    let text = "INSERT INTO filled (name) VALUES ('Ana'), ('Bor')";
    let set = db.ready(text).await;
    assert_eq!(set.filled_in, ["id", "made", "token", "seats"]);
    assert_eq!(db.dump("filled").await, empty, "a preview wrote");

    let made = made(&db, text).await;
    assert_eq!(cells(&made.rows[0].key), [Cell::int(1)]);
    assert_eq!(cells(&made.rows[1].key), [Cell::int(2)]);
    let after = cells(&made.rows[0].after);
    assert_eq!((&after[0], &after[3]), (&Cell::text("Ana"), &Cell::int(3)));
    assert!(after[1] != Cell::Null && after[2] != Cell::Null);
    assert_eq!(after[4], Cell::Null);
    assert!(all(&db.states(&made).await, RowState::After));

    let whole = db.dump("filled").await;
    let back = way_back(&made);
    assert_eq!(db.write(&back).await, CommitOutcome::Committed);
    assert_eq!(db.dump("filled").await, empty);
    // Taking the way back back puts the same rows there, not new ones like them.
    assert_eq!(db.write(&way_back(&back)).await, CommitOutcome::Committed);
    assert_eq!(db.dump("filled").await, whole);
}

pub async fn a_row_whose_key_is_the_next_number_can_be_added<E: Engine>() {
    let db = E::new().await;
    let set = made(&db, "INSERT INTO numbered (v) VALUES ('it''s')").await;
    assert_eq!(cells(&set.rows[0].key), [Cell::int(1)]);
    let own = made(&db, "INSERT INTO staff (id, boss) VALUES (9, NULL)").await;
    assert_eq!(cells(&own.rows[0].key), [Cell::int(9)]);
    assert!(all(&db.states(&own).await, RowState::After));
}

pub async fn rows_that_cannot_be_added_or_put_back_are_refused_before_a_review<E: Engine>() {
    let db = E::new().await;
    for &(sql, part) in E::refused_rows() {
        let reason = db.reason(sql).await;
        assert!(reason.contains(part), "{sql}: {reason}");
    }
}

pub async fn a_row_that_changed_since_is_neither_deleted_nor_taken_back<E: Engine>() {
    let db = E::new().await;
    let added = made(&db, "INSERT INTO filled (name) VALUES ('Ana')").await;
    let set = db.ready("DELETE FROM filled").await;
    db.sql("UPDATE filled SET note = 'mine'").await;
    for stale in [set, way_back(&added)] {
        let Err(NotApplied::Conflict(rows)) = db.writer(&stale).await.apply().await else {
            panic!("a changed row was deleted")
        };
        assert_eq!(rows[0].state, RowState::Other);
        assert_eq!(rows[0].changed, ["note"]);
    }
    let taken = db.ready("INSERT INTO staff (id) VALUES (9)").await;
    db.sql("INSERT INTO staff (id, boss) VALUES (9, 1)").await;
    let Err(NotApplied::Conflict(_)) = db.writer(&taken).await.apply().await else {
        panic!("a taken key was used")
    };
}

/// The review saw no row that refers to the deleted one, but there is one by now.
pub async fn a_rule_about_other_rows_undoes_the_change<E: Engine>() {
    let db = E::new().await;
    let set = db.ready("DELETE FROM staff WHERE id = 4").await;
    db.sql("INSERT INTO staff VALUES (5, 4)").await;
    let before = db.dump("staff").await;
    let why = db.failure(&set).await;
    assert!(why.contains("Rows of staff refer"), "{why}");
    let orphan = db
        .ready("INSERT INTO staff (id, boss) VALUES (8, 1), (9, 77)")
        .await;
    let why = db.failure(&orphan).await;
    assert!(why.contains("FOREIGN KEY"), "{why}");
    assert_eq!(db.dump("staff").await, before);
}

pub async fn an_account_for_updates_alone_adds_and_deletes_nothing<E: Engine>() {
    let db = E::new().await;
    let expected = db.identity().await;
    let check = async |login: &Login, rights| {
        check_writer(
            &db.endpoint(login, None),
            &db.credentials(login),
            &expected,
            rights,
        )
        .await
    };
    check(db.row_login(), WriteRights::EveryRow).await.unwrap();
    let error = check(db.row_login(), WriteRights::UpdateRows)
        .await
        .unwrap_err();
    assert_eq!(error.code, mirno_contracts::ErrorCode::CapabilityDisabled);
    let before = db.dump("staff").await;
    for text in [
        "DELETE FROM staff WHERE id = 4",
        "INSERT INTO staff (id) VALUES (9)",
    ] {
        let set = db.ready(text).await;
        let mut writer = db
            .open_as(db.writer_login(), &set, E::LIMITS)
            .await
            .unwrap();
        let Err(NotApplied::Failed(error)) = writer.apply().await else {
            panic!("{text} went through")
        };
        assert_eq!(
            error.code,
            mirno_contracts::ErrorCode::PermissionDenied,
            "{}",
            error.message
        );
    }
    assert_eq!(db.dump("staff").await, before);
}

/// The keys that the server gave are known before the commit, so the rows can be looked for.
pub async fn added_rows_are_found_after_a_commit_whose_answer_is_lost<E: Engine>() {
    let db = E::new().await;
    let set = db.ready("INSERT INTO filled (name) VALUES ('Ana')").await;
    let proxy = db.proxy().await;
    let mut writer = db.writer_through(&proxy, &set, E::LIMITS).await;
    let made = writer.apply().await.unwrap();
    assert!(all(&db.states(&made).await, RowState::Before));
    proxy.line.send(Line::Held).unwrap();
    let (outcome, ()) = tokio::join!(writer.commit(), async {
        db.wait_until_written(&made).await;
        proxy.line.send(Line::Cut).unwrap();
    });
    assert_eq!(outcome, CommitOutcome::Unknown);
    assert!(all(&db.states(&made).await, RowState::After));
}
