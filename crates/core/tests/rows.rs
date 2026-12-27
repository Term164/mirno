#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "tests"
)]
//! Rows that a person adds to a table or deletes from it, on real files: only on Local, with the
//! same review, receipt and way back as a changed value.

mod common;

use common::*;
use mirno_contracts::*;
use rusqlite::Connection as Sqlite;
use std::sync::atomic::Ordering;

const TEAMS: &str = "CREATE TABLE teams (id INTEGER PRIMARY KEY, name TEXT NOT NULL,
    size INTEGER DEFAULT 5, open BOOLEAN, made TEXT DEFAULT CURRENT_TIMESTAMP, note TEXT);
  INSERT INTO teams VALUES (1, 'Red', 2, 1, 'then', NULL), (2, 'Blue', 3, 0, 'then', 'x'),
    (3, 'Green', 4, NULL, 'then', NULL);";

fn teams(b: &Bench, connection: &str) -> Vec<String> {
    let db = Sqlite::open(b.files.path(connection)).unwrap();
    let mut statement = db
        .prepare("SELECT id || quote(name) || quote(size) || quote(open) || quote(note) FROM teams ORDER BY id")
        .unwrap();
    let rows = statement.query_map([], |row| row.get(0)).unwrap();
    rows.map(Result::unwrap).collect()
}

async fn bench() -> Bench {
    let b = Bench::new().await;
    for id in [LOCAL, SANDBOX, PROD] {
        b.sql(id, TEAMS);
    }
    b
}

fn plan_of(proposal: &Proposal) -> &ChangePlan {
    match &proposal.state {
        ProposalState::Previewed { plan, .. } => plan,
        other => panic!("{other:?}"),
    }
}

fn ineligible(proposal: &Proposal) -> &str {
    match &proposal.state {
        ProposalState::Ineligible { reason } => reason,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn deleted_rows_are_reviewed_deleted_and_put_back() {
    let mut b = bench().await;
    let original = teams(&b, LOCAL);
    let result = b
        .read(LOCAL, "SELECT name, id FROM teams ORDER BY id DESC")
        .await;
    let draft = b.delete_rows(&result.result_id, &[0, 2, 0]).await.unwrap();
    assert_eq!(
        draft.proposed_sql,
        "DELETE FROM \"teams\"\nWHERE \"id\" IN (3, 1)"
    );
    assert_eq!(draft.title, "Delete 2 rows from teams");
    let subject = b.preview(&draft).await.unwrap();
    let plan = plan_of(&subject.proposal);
    assert_eq!(plan.action, ChangeAction::Delete);
    assert_eq!(plan.rows.len(), 2);
    // Also what the result did not show.
    assert_eq!(plan.rows[0].before.len(), 5);
    assert!(plan.rows[0].after.is_empty());
    assert_eq!(teams(&b, LOCAL), original);

    let first = receipt(&b.apply(&draft).await);
    assert_eq!((first.action, first.rows), (ChangeAction::Delete, 2));
    assert_eq!(teams(&b, LOCAL), original[1..2]);
    let prompt = b.h.confirm.changes.lock().unwrap().last().unwrap().clone();
    assert_eq!(
        (prompt.action, prompt.is_revert),
        (ChangeAction::Delete, false)
    );

    let back = b.revert(&first.id).await.unwrap();
    assert!(
        back.proposed_sql.starts_with("INSERT"),
        "{}",
        back.proposed_sql
    );
    assert!(back.intent.contains("Put back what"), "{}", back.intent);
    let second = receipt(&b.apply(&back).await);
    assert_eq!(second.action, ChangeAction::Insert);
    assert_eq!(teams(&b, LOCAL), original);
}

#[tokio::test]
async fn an_added_row_keeps_what_the_database_filled_in_for_its_way_back() {
    let mut b = bench().await;
    let original = teams(&b, LOCAL);
    let result = b.read(LOCAL, "SELECT * FROM teams").await;
    let ResultEditing::Editable { rows, .. } = b.editing(&result.result_id).await.unwrap() else {
        panic!()
    };
    let RowEditing::Allowed { columns } = rows else {
        panic!("{rows:?}")
    };
    let known: Vec<(&str, bool, bool)> = columns
        .iter()
        .map(|column| (column.name.as_str(), column.nullable, column.has_default))
        .collect();
    assert_eq!(
        known,
        [
            ("id", false, true),
            ("name", false, false),
            ("size", true, true),
            ("open", true, false),
            ("made", true, true),
            ("note", true, false)
        ]
    );
    assert_eq!(columns[3].choices, ["true", "false"]);

    let draft = b
        .add_row(
            &result.result_id,
            &[
                ("name", Some("O'Hara")),
                ("open", Some("true")),
                ("note", None),
            ],
        )
        .await
        .unwrap();
    assert_eq!(
        draft.proposed_sql,
        "INSERT INTO \"teams\" (\"name\", \"open\", \"note\")\nVALUES ('O''Hara', TRUE, NULL)"
    );
    assert_eq!(draft.title, "Add a row to teams");
    let subject = b.preview(&draft).await.unwrap();
    let plan = plan_of(&subject.proposal);
    assert_eq!(plan.action, ChangeAction::Insert);
    assert_eq!(plan.filled_in, ["id", "size", "made"]);
    assert!(plan.rows[0].key.is_empty() && plan.rows[0].before.is_empty());
    let shown: Vec<&str> = plan.rows[0]
        .after
        .iter()
        .map(|c| c.column.as_str())
        .collect();
    assert_eq!(shown, ["name", "open", "note"]);

    let first = receipt(&b.apply(&draft).await);
    assert_eq!((first.action, first.rows), (ChangeAction::Insert, 1));
    assert_eq!(teams(&b, LOCAL)[3], "4'O''Hara'51NULL");
    // Taken back by the key that the database gave it.
    let back = b.revert(&first.id).await.unwrap();
    b.sql(LOCAL, "UPDATE teams SET note = 'mine' WHERE id = 4");
    let subject = b.preview(&back).await.unwrap();
    let ProposalState::Conflict { summary, .. } = &subject.proposal.state else {
        panic!("{:?}", subject.proposal.state)
    };
    assert_eq!(
        summary,
        "Row 4 of teams changed after this change added it. The revert is paused. No rows were deleted."
    );
    b.sql(LOCAL, "UPDATE teams SET note = NULL WHERE id = 4");
    b.apply(&back).await;
    assert_eq!(teams(&b, LOCAL), original);
}

#[tokio::test]
async fn everywhere_but_on_local_rows_are_only_updated() {
    let mut b = bench().await;
    for id in [SANDBOX, PROD] {
        let original = teams(&b, id);
        let result = b.read(id, "SELECT * FROM teams").await;
        let ResultEditing::Editable { rows, .. } = b.editing(&result.result_id).await.unwrap()
        else {
            panic!()
        };
        let RowEditing::Refused { reason } = rows else {
            panic!("{rows:?}")
        };
        assert!(reason.contains("only on Local"), "{reason}");
        for refused in [
            b.delete_rows(&result.result_id, &[0]).await,
            b.add_row(&result.result_id, &[("name", Some("x"))]).await,
        ] {
            let error = refused.unwrap_err();
            assert_eq!(error.code, ErrorCode::CapabilityDisabled);
            assert_eq!(error.message, reason);
        }
        // A statement that somebody wrote takes no other way.
        for sql in [
            "DELETE FROM teams WHERE id = 1",
            "INSERT INTO teams (name) VALUES ('x')",
        ] {
            let subject = b.preview(&b.draft(id, sql).await).await.unwrap();
            assert!(ineligible(&subject.proposal).contains("only on Local"));
        }
        assert_eq!(teams(&b, id), original);
    }
    assert_eq!(b.files.writers.load(Ordering::SeqCst), 0);
}

/// The way back of a deletion adds rows, so it is refused as well once the connection counts as
/// something else than Local.
#[tokio::test]
async fn a_connection_that_is_no_longer_local_does_not_put_rows_back() {
    let b = bench().await;
    let draft = b.draft(LOCAL, "DELETE FROM teams WHERE id = 1").await;
    let first = receipt(&b.apply(&draft).await);
    let left = teams(&b, LOCAL);
    b.h.service
        .update_connection(seed(LOCAL, Environment::Production, false))
        .await
        .unwrap();
    let back = b.revert(&first.id).await.unwrap();
    let subject = b.preview(&back).await.unwrap();
    assert!(ineligible(&subject.proposal).contains("only on Local"));
    assert_eq!(teams(&b, LOCAL), left);
}

#[tokio::test]
async fn a_table_with_a_restricted_column_keeps_its_rows() {
    let mut b = bench().await;
    let result = b.read(LOCAL, "SELECT id, status FROM accounts").await;
    let error = b.delete_rows(&result.result_id, &[0]).await.unwrap_err();
    assert!(error.message.contains("restricted column"), "{error:?}");
    let sql = "INSERT INTO accounts (id, status) VALUES (1, 'x')";
    let subject = b.preview(&b.draft(LOCAL, sql).await).await.unwrap();
    assert!(ineligible(&subject.proposal).contains("restricted column"));
}

#[tokio::test]
async fn a_row_that_does_not_fit_is_refused_before_it_is_drafted() {
    let mut b = bench().await;
    let result = b.read(LOCAL, "SELECT id, name FROM teams").await;
    for (values, part) in [
        (&[][..], "at least one column"),
        (
            &[("name", None)][..],
            "name: This column does not take NULL",
        ),
        (&[("size", Some("many"))][..], "size: Write a whole number"),
        (&[("gone", Some("x"))][..], "no such column"),
        (&[("note", Some("x"))][..], "name needs a value"),
        (
            &[("name", Some("a")), ("name", Some("b"))][..],
            "only one value",
        ),
    ] {
        let error = b.add_row(&result.result_id, values).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert!(error.message.contains(part), "{error:?}");
    }
    let error = b.delete_rows(&result.result_id, &[]).await.unwrap_err();
    assert!(error.message.contains("Select the rows"), "{error:?}");
    let error = b.delete_rows(&result.result_id, &[9]).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ResultExpired);
}

#[tokio::test]
async fn a_conflict_says_what_was_not_done() {
    let b = bench().await;
    let taken = b
        .draft(LOCAL, "INSERT INTO teams (id, name) VALUES (9, 'Nine')")
        .await;
    let gone = b.draft(LOCAL, "DELETE FROM teams WHERE id = 2").await;
    for (draft, edit, said) in [
        (
            taken,
            "INSERT INTO teams (id, name) VALUES (9, 'Mine')",
            "Row 9 of teams exists already. No rows were added.",
        ),
        (
            gone,
            "DELETE FROM teams WHERE id = 2",
            "Row 2 of teams was deleted since the review. No rows were deleted.",
        ),
    ] {
        let preview = preview_id(&b.preview(&draft).await.unwrap().proposal);
        b.sql(LOCAL, edit);
        let (subject, _) = b.approve(&draft.id, &preview).await.unwrap();
        let ProposalState::Conflict { summary, .. } = &subject.proposal.state else {
            panic!("{:?}", subject.proposal.state)
        };
        assert_eq!(summary, said);
    }
}

/// The receipt was kept before the commit, with the key the database gave the row, so the rows can
/// be compared after the program was stopped.
#[tokio::test]
async fn a_program_that_stops_at_the_commit_can_still_find_the_rows() {
    for (sql, saves) in [
        ("INSERT INTO teams (name) VALUES ('new')", true),
        ("INSERT INTO teams (name) VALUES ('new')", false),
        ("DELETE FROM teams WHERE id = 1", true),
        ("DELETE FROM teams WHERE id = 1", false),
    ] {
        let b = bench().await;
        b.breaks(Fault::NeverReturns { saves });
        let draft = b.draft(LOCAL, sql).await;
        let preview = preview_id(&b.preview(&draft).await.unwrap().proposal);
        let session = b.h.service.open_review_session();
        let request = ReviewRequestEnvelope {
            protocol: PROTOCOL_VERSION,
            request_id: "r".into(),
            request: ReviewRequest::AskApproval {
                proposal_id: draft.id.clone(),
                preview_id: preview,
            },
        };
        let asked = tokio::spawn(async move { session.handle(request).await });
        wait_until("the receipt is kept", async || {
            b.receipts().await.first().map(|r| r.state) == Some(ReceiptState::Pending)
        })
        .await;
        asked.abort();
        let b = b.restart().await;
        let kept = b.receipts().await[0].clone();
        assert_eq!(kept.state, ReceiptState::Unknown);
        let check = Request::CheckOutcome {
            receipt_id: kept.id,
        };
        let Response::CheckOutcome { receipt } = b.h.req(check).await.unwrap() else {
            panic!()
        };
        let found = receipt.evidence.unwrap();
        assert_eq!(
            (found.new_values, found.old_values),
            if saves { (1, 0) } else { (0, 1) },
            "{sql}"
        );
    }
}
