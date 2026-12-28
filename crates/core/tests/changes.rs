#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "tests"
)]
//! From a draft to a receipt and back, on real files: what an approval is bound to, what a
//! conflict, a lost answer and a stopped program leave, and what a person can do then.

mod common;

use common::*;
use mirno_contracts::*;
use mirno_core::{ConnectionSeed, ReviewedIn};
use rusqlite::Connection as Sqlite;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, atomic::Ordering},
};

const DISABLE: &str = "UPDATE accounts SET status = 'inactive' WHERE id IN (104, 118, 203)";

#[tokio::test]
async fn three_updates_and_their_revert_leave_the_original_values_and_two_receipts() {
    let b = Bench::new().await;
    let original = b.rows(PROD);
    let draft = b.draft(PROD, DISABLE).await;
    let subject = b.preview(&draft).await.unwrap();
    let ProposalState::Previewed { plan, recovery, .. } = &subject.proposal.state else {
        panic!()
    };
    assert_eq!(plan.rows.len(), 3);
    assert_eq!(plan.rows[1].key[0].value, Cell::int(118));
    assert_eq!(plan.rows[1].before[0].value, Cell::text("active"));
    assert_eq!(plan.rows[1].after[0].value, Cell::text("inactive"));
    assert_eq!(*recovery, RecoveryCoverage::Revert { retention_days: 7 });
    assert_eq!(b.rows(PROD), original);

    let (subject, approved) = b
        .approve(&draft.id, &preview_id(&subject.proposal))
        .await
        .unwrap();
    assert!(approved);
    let first = receipt(&subject);
    assert_eq!((first.state, first.rows), (ReceiptState::Committed, 3));
    assert!(first.committed_at.is_some() && first.recovery_expires_at.is_some());
    assert_ne!(b.rows(PROD), original);
    let prompt = b.h.confirm.changes.lock().unwrap()[0].clone();
    assert_eq!(prompt.environment, Environment::Production);
    assert_eq!((prompt.rows.len(), prompt.is_revert), (3, false));
    // The dialog names the server as the review window does, with a warning when it has one.
    let Response::Bootstrap { connections, .. } = b.h.req(Request::Bootstrap).await.unwrap() else {
        panic!()
    };
    let shown = connections
        .iter()
        .find(|c| c.name == prompt.connection_name);
    assert_eq!(prompt.endpoint_label, shown.unwrap().endpoint);

    let back = b.revert(&first.id).await.unwrap();
    // Asking twice does not make a second one.
    assert_eq!(b.revert(&first.id).await.unwrap().id, back.id);
    let second = receipt(&b.apply(&back).await);
    assert_eq!(b.rows(PROD), original);
    assert!(b.h.confirm.changes.lock().unwrap()[1].is_revert);
    let receipts = b.receipts().await;
    assert_eq!(receipts.len(), 2);
    let kept = receipts.iter().find(|r| r.id == first.id).unwrap();
    assert_eq!(kept.reverted_by, Some(second.id.clone()));
    assert_eq!(second.reverts, Some(first.id.clone()));
    let error = b.revert(&first.id).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Conflict);
    assert_eq!(b.files.writers.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn an_approval_works_once_and_only_for_its_own_preview() {
    let b = Bench::new().await;
    let draft = b.draft(LOCAL, DISABLE).await;
    let other = b
        .draft(LOCAL, "UPDATE accounts SET note = 'n' WHERE id = 300")
        .await;
    let first = preview_id(&b.preview(&draft).await.unwrap().proposal);
    let of_other = preview_id(&b.preview(&other).await.unwrap().proposal);
    let second = preview_id(&b.preview(&draft).await.unwrap().proposal);
    // An earlier preview, that of another proposal, and one that never was.
    for wrong in [&first, &of_other, &PreviewId::generate()] {
        let error = b.approve(&draft.id, wrong).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::PreviewExpired);
    }
    assert!(b.h.confirm.changes.lock().unwrap().is_empty());
    b.approve(&draft.id, &second).await.unwrap();
    let after = b.rows(LOCAL);
    let error = b.approve(&draft.id, &second).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PreviewExpired);
    assert_eq!(
        b.preview(&draft).await.unwrap_err().code,
        ErrorCode::Conflict
    );
    assert_eq!(b.rows(LOCAL), after);
    assert_eq!(b.receipts().await.len(), 1);
    assert_eq!(b.files.writers.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn of_two_approvals_at_the_same_moment_only_one_writes() {
    let b = Bench::new().await;
    let draft = b.draft(LOCAL, DISABLE).await;
    let preview = preview_id(&b.preview(&draft).await.unwrap().proposal);
    let one = || b.approve(&draft.id, &preview);
    let (first, second, third) = tokio::join!(one(), one(), one());
    let approved = [first, second, third]
        .into_iter()
        .filter(|answer| matches!(answer, Ok((_, true))))
        .count();
    assert_eq!(approved, 1);
    assert_eq!(b.receipts().await.len(), 1);
    assert_eq!(b.files.writers.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn a_change_that_is_discarded_or_looked_up_again_while_the_dialog_is_open_is_not_made() {
    let b = Bench::new().await;
    let before = b.rows(LOCAL);
    for discards in [true, false] {
        let draft = b.draft(LOCAL, DISABLE).await;
        let preview = preview_id(&b.preview(&draft).await.unwrap().proposal);
        let (main, review) = (
            b.h.service.open_session().0,
            b.h.service.open_review_session(),
        );
        let proposal_id = draft.id.clone();
        *b.h.confirm.meanwhile.lock().unwrap() = Some(Box::new(move || {
            Box::pin(async move {
                if discards {
                    let request = Request::DiscardProposal { proposal_id };
                    let envelope = RequestEnvelope {
                        protocol: PROTOCOL_VERSION,
                        request_id: "r".into(),
                        request,
                    };
                    main.handle(envelope).await;
                } else {
                    let request = ReviewRequestEnvelope {
                        protocol: PROTOCOL_VERSION,
                        request_id: "r".into(),
                        request: ReviewRequest::Preview { proposal_id },
                    };
                    review.handle(request).await;
                }
            })
        }));
        let error = b.approve(&draft.id, &preview).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::PreviewExpired);
    }
    assert_eq!(b.rows(LOCAL), before);
    assert_eq!(b.files.writers.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_no_in_the_dialog_changes_nothing_and_the_preview_stays() {
    let b = Bench::new().await;
    let before = b.rows(LOCAL);
    let draft = b.draft(LOCAL, DISABLE).await;
    let preview = preview_id(&b.preview(&draft).await.unwrap().proposal);
    b.h.confirm.allow_changes.store(false, Ordering::SeqCst);
    let (subject, approved) = b.approve(&draft.id, &preview).await.unwrap();
    assert!(!approved);
    assert_eq!(preview_id(&subject.proposal), preview);
    assert_eq!(b.rows(LOCAL), before);
    assert_eq!(b.files.writers.load(Ordering::SeqCst), 0);
    b.h.confirm.allow_changes.store(true, Ordering::SeqCst);
    assert!(b.approve(&draft.id, &preview).await.unwrap().1);
}

#[tokio::test]
async fn a_preview_ends_after_five_minutes_also_while_the_dialog_is_open() {
    let b = Bench::new().await;
    let before = b.rows(LOCAL);
    let draft = b.draft(LOCAL, DISABLE).await;
    let preview = preview_id(&b.preview(&draft).await.unwrap().proposal);
    b.h.clock.advance(300);
    let error = b.approve(&draft.id, &preview).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PreviewExpired);
    assert_eq!(b.proposal(&draft.id).await.state, ProposalState::Expired);

    let preview = preview_id(&b.preview(&draft).await.unwrap().proposal);
    let clock = Arc::clone(&b.h.clock);
    *b.h.confirm.meanwhile.lock().unwrap() = Some(Box::new(move || {
        Box::pin(async move { clock.advance(300) })
    }));
    let error = b.approve(&draft.id, &preview).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PreviewExpired);
    assert_eq!(b.rows(LOCAL), before);
    assert_eq!(b.files.writers.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_changed_connection_ends_a_preview_also_while_the_dialog_is_open() {
    let b = Bench::new().await;
    let before = b.rows(LOCAL);
    let draft = b.draft(LOCAL, DISABLE).await;
    let changed = |restricted: &str| ConnectionSeed {
        restricted_columns: vec![("accounts".into(), restricted.into())],
        ..seed(LOCAL, Environment::Local, false)
    };
    let preview = preview_id(&b.preview(&draft).await.unwrap().proposal);
    let (service, next) = (Arc::clone(&b.h.service), changed("note"));
    *b.h.confirm.meanwhile.lock().unwrap() = Some(Box::new(move || {
        Box::pin(async move { service.update_connection(next).await.unwrap() })
    }));
    let error = b.approve(&draft.id, &preview).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::TargetChanged);
    assert_eq!(b.proposal(&draft.id).await.state, ProposalState::Expired);
    // The draft was written for the connection as it was.
    let error = b.preview(&draft).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::TargetChanged);
    assert_eq!(b.rows(LOCAL), before);
    assert_eq!(b.files.writers.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn another_file_under_the_same_name_is_not_written() {
    let b = Bench::new().await;
    let draft = b.draft(LOCAL, DISABLE).await;
    let preview = preview_id(&b.preview(&draft).await.unwrap().proposal);
    if !b.files.replace(LOCAL, SANDBOX) {
        return;
    }
    let before = b.rows(LOCAL);
    let (subject, _) = b.approve(&draft.id, &preview).await.unwrap();
    let error = failure(&subject.proposal.state);
    assert_eq!(error.code, ErrorCode::IdentityMismatch);
    assert_eq!(b.rows(LOCAL), before);
    assert!(b.receipts().await.is_empty());
}

#[tokio::test]
async fn an_edit_during_the_review_stops_the_whole_change() {
    let b = Bench::new().await;
    let draft = b.draft(LOCAL, DISABLE).await;
    let preview = preview_id(&b.preview(&draft).await.unwrap().proposal);
    b.sql(
        LOCAL,
        "UPDATE accounts SET note = 'mine' WHERE id IN (118, 300)",
    );
    let edited = b.rows(LOCAL);
    let (subject, approved) = b.approve(&draft.id, &preview).await.unwrap();
    assert!(approved);
    let ProposalState::Conflict { summary, rows } = &subject.proposal.state else {
        panic!("{:?}", subject.proposal.state)
    };
    assert_eq!(
        summary,
        "Row 118 of accounts changed since the review. No rows were updated."
    );
    assert_eq!(rows.len(), 1);
    assert_eq!(b.rows(LOCAL), edited);
    assert!(b.receipts().await.is_empty());
    // With current values it works.
    assert_eq!(receipt(&b.apply(&draft).await).rows, 3);
}

#[tokio::test]
async fn an_edit_after_the_change_pauses_the_revert_until_it_is_gone() {
    let b = Bench::new().await;
    let original = b.rows(LOCAL);
    let first = receipt(&b.apply(&b.draft(LOCAL, DISABLE).await).await);
    b.sql(LOCAL, "UPDATE accounts SET note = 'mine' WHERE id = 118");
    let edited = b.rows(LOCAL);
    let back = b.revert(&first.id).await.unwrap();
    let subject = b.preview(&back).await.unwrap();
    let ProposalState::Conflict { summary, rows } = &subject.proposal.state else {
        panic!("{:?}", subject.proposal.state)
    };
    assert_eq!(
        summary,
        "Row 118 of accounts changed after this update. The revert is paused. No rows were updated."
    );
    assert_eq!(rows.len(), 1);
    // The values of the change are as it left them, so the reason has to be named.
    assert_eq!(rows[0].before, rows[0].after);
    assert_eq!(rows[0].also_changed, ["note"]);
    assert_eq!(b.rows(LOCAL), edited);
    b.sql(LOCAL, "UPDATE accounts SET note = NULL WHERE id = 118");
    let again = b.revert(&first.id).await.unwrap();
    assert_eq!(again.id, back.id);
    b.apply(&again).await;
    assert_eq!(b.rows(LOCAL), original);
}

#[tokio::test]
async fn a_revert_is_only_for_the_database_that_was_changed() {
    let b = Bench::new().await;
    let first = receipt(&b.apply(&b.draft(LOCAL, DISABLE).await).await);
    let back = b.revert(&first.id).await.unwrap();
    let error =
        b.h.req(Request::CopyProposal {
            proposal_id: back.id.clone(),
            connection_id: SANDBOX.into(),
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    if !b.files.replace(LOCAL, SANDBOX) {
        return;
    }
    let before = b.rows(LOCAL);
    let error = b.preview(&back).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::IdentityMismatch);
    assert_eq!(b.rows(LOCAL), before);
}

#[tokio::test]
async fn what_mirno_does_not_change_says_why_and_offers_no_approval() {
    let b = Bench::new().await;
    let before = b.rows(LOCAL);
    for (sql, part) in [
        ("DELETE FROM accounts WHERE id = 104", "restricted column"),
        (
            "DROP TABLE accounts",
            "Only an UPDATE, an INSERT or a DELETE",
        ),
        ("UPDATE keyless SET a = 'y'", "no primary key"),
        (
            "UPDATE accounts SET recovery_code = 'x'",
            "restricted column",
        ),
        ("UPDATE accounts SET note = recovery_code", "recovery_code"),
        ("UPDATE accounts SET note = nope", "nope"),
    ] {
        let draft = b.draft(LOCAL, sql).await;
        let subject = b.preview(&draft).await.unwrap();
        let ProposalState::Ineligible { reason } = &subject.proposal.state else {
            panic!("{sql}: {:?}", subject.proposal.state)
        };
        assert!(reason.contains(part), "{sql}: {reason}");
        let error = b
            .approve(&draft.id, &PreviewId::generate())
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::PreviewExpired);
    }
    assert_eq!(b.rows(LOCAL), before);
}

#[tokio::test]
async fn a_change_whose_way_back_cannot_be_kept_is_not_made() {
    let b = Bench::new().await;
    let before = b.rows(LOCAL);
    let draft = b.draft(LOCAL, DISABLE).await;
    let preview = preview_id(&b.preview(&draft).await.unwrap().proposal);
    Sqlite::open(b.h.dir.join("mirno.sqlite3"))
        .unwrap()
        .execute_batch("DROP TABLE recoveries")
        .unwrap();
    let (subject, _) = b.approve(&draft.id, &preview).await.unwrap();
    let error = failure(&subject.proposal.state);
    assert_eq!(error.code, ErrorCode::SecureStorageUnavailable);
    assert_eq!(b.rows(LOCAL), before);
    assert!(b.receipts().await.is_empty());
    // The writer let go of the file.
    b.sql(LOCAL, "UPDATE accounts SET note = 'free' WHERE id = 300");
}

#[tokio::test]
async fn a_lost_answer_stays_unknown_until_a_person_decides() {
    for saves in [true, false] {
        let b = Bench::new().await;
        b.breaks(Fault::LosesAnswer { saves });
        let draft = b.draft(LOCAL, DISABLE).await;
        let unknown = receipt(&b.apply(&draft).await);
        assert_eq!(unknown.state, ReceiptState::Unknown);
        assert!(unknown.committed_at.is_none());
        let after = b.rows(LOCAL);
        // It cannot be tried again or taken back.
        assert!(b.preview(&draft).await.is_err());
        assert!(b.revert(&unknown.id).await.is_err());

        let check = Request::CheckOutcome {
            receipt_id: unknown.id.clone(),
        };
        let Response::CheckOutcome { receipt } = b.h.req(check).await.unwrap() else {
            panic!()
        };
        assert_eq!(receipt.state, ReceiptState::Unknown);
        let evidence = receipt.evidence.unwrap();
        let expected = if saves { (3, 0, 0) } else { (0, 3, 0) };
        assert_eq!(
            (evidence.new_values, evidence.old_values, evidence.other),
            expected
        );

        let settle = || Request::SettleOutcome {
            receipt_id: unknown.id.clone(),
            saved: saves,
        };
        b.h.confirm.allow_changes.store(false, Ordering::SeqCst);
        let error = b.h.req(settle()).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::PermissionDenied);
        assert_eq!(b.receipts().await[0].state, ReceiptState::Unknown);
        b.h.confirm.allow_changes.store(true, Ordering::SeqCst);
        b.h.req(settle()).await.unwrap();
        let settled = b.receipts().await.remove(0);
        let state = b.proposal(&draft.id).await.state;
        if saves {
            assert_eq!(settled.state, ReceiptState::Committed);
            assert!(matches!(state, ProposalState::Committed { .. }));
            b.revert(&unknown.id).await.unwrap();
        } else {
            assert_eq!(settled.state, ReceiptState::NotCommitted);
            assert!(matches!(state, ProposalState::Failed { .. }));
            assert!(b.revert(&unknown.id).await.is_err());
        }
        assert_eq!(
            b.h.req(settle()).await.unwrap_err().code,
            ErrorCode::Conflict
        );
        assert_eq!(b.rows(LOCAL), after);
        assert_eq!(b.files.writers.load(Ordering::SeqCst), 1);
    }
}

/// Nobody can settle a change that the database is still working on, because it can still be
/// saved. Its answer settles it, however late.
#[tokio::test]
async fn a_late_answer_settles_the_change_and_nothing_else_can_before() {
    let b = Bench::new().await;
    b.breaks(Fault::AnswersLate);
    let draft = b.draft(LOCAL, DISABLE).await;
    let unknown = receipt(&b.apply(&draft).await);
    assert_eq!(unknown.state, ReceiptState::Unknown);
    let receipt_id = unknown.id.clone();
    for request in [
        Request::CheckOutcome {
            receipt_id: receipt_id.clone(),
        },
        Request::SettleOutcome {
            receipt_id: receipt_id.clone(),
            saved: false,
        },
        Request::ForgetRecovery {
            receipt_id: receipt_id.clone(),
        },
    ] {
        assert_eq!(b.h.req(request).await.unwrap_err().code, ErrorCode::Busy);
    }
    b.files.go_on.notify_one();
    wait_until("the late answer is kept", async || {
        b.receipts().await[0].state == ReceiptState::Committed
    })
    .await;
    assert!(matches!(
        b.proposal(&draft.id).await.state,
        ProposalState::Committed { .. }
    ));
    *b.files.fault.lock().unwrap() = None;
    b.apply(&b.revert(&receipt_id).await.unwrap()).await;
    assert_eq!(b.receipts().await.len(), 2);
}

#[tokio::test]
async fn a_program_that_stops_at_the_commit_finds_an_unknown_outcome_at_the_next_start() {
    for saves in [true, false] {
        let b = Bench::new().await;
        b.breaks(Fault::NeverReturns { saves });
        let draft = b.draft(LOCAL, DISABLE).await;
        let preview = preview_id(&b.preview(&draft).await.unwrap().proposal);
        let (session, request) = (
            b.h.service.open_review_session(),
            ReviewRequestEnvelope {
                protocol: PROTOCOL_VERSION,
                request_id: "r".into(),
                request: ReviewRequest::AskApproval {
                    proposal_id: draft.id.clone(),
                    preview_id: preview,
                },
            },
        );
        let asked = tokio::spawn(async move { session.handle(request).await });
        wait_until("the receipt is kept", async || {
            b.receipts().await.first().map(|r| r.state) == Some(ReceiptState::Pending)
        })
        .await;
        assert_eq!(b.proposal(&draft.id).await.state, ProposalState::Executing);
        asked.abort();
        let b = b.restart().await;
        assert_eq!(b.receipts().await[0].state, ReceiptState::Unknown);
        assert!(matches!(
            b.proposal(&draft.id).await.state,
            ProposalState::OutcomeUnknown { .. }
        ));
        let check = Request::CheckOutcome {
            receipt_id: b.receipts().await[0].id.clone(),
        };
        let Response::CheckOutcome { receipt } = b.h.req(check).await.unwrap() else {
            panic!()
        };
        let found = receipt.evidence.unwrap();
        assert_eq!(found.new_values, if saves { 3 } else { 0 });
        assert_eq!(found.old_values, if saves { 0 } else { 3 });
    }
}

#[tokio::test]
async fn a_restart_ends_previews_and_keeps_receipts_and_the_way_back() {
    let b = Bench::new().await;
    let original = b.rows(LOCAL);
    let first = receipt(&b.apply(&b.draft(LOCAL, DISABLE).await).await);
    let waiting = b
        .draft(LOCAL, "UPDATE accounts SET note = 'n' WHERE id = 300")
        .await;
    let preview = preview_id(&b.preview(&waiting).await.unwrap().proposal);
    let b = b.restart().await;
    assert_eq!(b.proposal(&waiting.id).await.state, ProposalState::Expired);
    assert_eq!(
        b.approve(&waiting.id, &preview).await.unwrap_err().code,
        ErrorCode::PreviewExpired
    );
    b.apply(&b.revert(&first.id).await.unwrap()).await;
    assert_eq!(b.rows(LOCAL), original);
}

#[tokio::test]
async fn a_change_that_cannot_be_read_does_not_keep_mirno_from_starting() {
    let b = Bench::new().await;
    let old = receipt(&b.apply(&b.draft(LOCAL, DISABLE).await).await);
    let text = "UPDATE accounts SET note = 'n' WHERE id = 300";
    let new = receipt(&b.apply(&b.draft(LOCAL, text).await).await);
    let file = b.h.dir.join("mirno.sqlite3");
    // As a build with another form would leave them, once it did not get as far as an answer.
    let raw = Sqlite::open(&file).unwrap();
    for (table, column) in [("receipts", "id"), ("recoveries", "receipt_id")] {
        let sql = format!("UPDATE {table} SET format = 99 WHERE {column} = ?1");
        raw.execute(&sql, [old.id.as_str()]).unwrap();
    }
    raw.execute(
        "UPDATE proposals SET format = 99 WHERE id = ?1",
        [old.proposal_id.as_str()],
    )
    .unwrap();
    drop(raw);
    // Its old values are deleted when their time is over, like all others.
    let b = b.restart_later(8).await;
    let left = b.receipts().await;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, new.id);
    let kept: i64 = Sqlite::open(file)
        .unwrap()
        .query_row("SELECT count(*) FROM recoveries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(kept, 0);
}

#[tokio::test]
async fn the_way_back_is_deleted_after_seven_days_or_when_a_person_says_so() {
    let b = Bench::new().await;
    let first = receipt(&b.apply(&b.draft(LOCAL, DISABLE).await).await);
    let text = "UPDATE accounts SET note = 'n' WHERE id = 300";
    let second = receipt(&b.apply(&b.draft(LOCAL, text).await).await);
    // A preview of the revert holds the same values, so it ends as well.
    let back = b.revert(&first.id).await.unwrap();
    let preview = preview_id(&b.preview(&back).await.unwrap().proposal);
    let forget = Request::ForgetRecovery {
        receipt_id: first.id.clone(),
    };
    b.h.req(forget).await.unwrap();
    assert!(b.approve(&back.id, &preview).await.is_err());
    assert!(matches!(
        b.preview(&back).await.unwrap().proposal.state,
        ProposalState::Ineligible { .. }
    ));
    b.h.clock.advance(7 * 24 * 60 * 60);
    let error = b.revert(&second.id).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Conflict);
    let b = b.restart_later(8).await;
    let receipts = b.receipts().await;
    assert_eq!(receipts.len(), 2);
    for receipt in receipts {
        assert_eq!(receipt.state, ReceiptState::Committed);
        assert!(matches!(receipt.recovery, RecoveryCoverage::None { .. }));
        assert_eq!(receipt.recovery_expires_at, None);
    }
    let left: i64 = Sqlite::open(b.h.dir.join("mirno.sqlite3"))
        .unwrap()
        .query_row("SELECT count(*) FROM recoveries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(left, 0);
}

/// A paused revert shows the values that stand in its way, and keeps them with its state.
#[tokio::test]
async fn a_paused_revert_does_not_outlive_the_old_values() {
    let b = Bench::new().await;
    let first = receipt(&b.apply(&b.draft(LOCAL, DISABLE).await).await);
    b.sql(LOCAL, "UPDATE accounts SET note = 'mine' WHERE id = 118");
    let back = b.revert(&first.id).await.unwrap();
    b.preview(&back).await.unwrap();
    assert!(matches!(
        b.proposal(&back.id).await.state,
        ProposalState::Conflict { .. }
    ));
    let forget = Request::ForgetRecovery {
        receipt_id: first.id.clone(),
    };
    b.h.req(forget).await.unwrap();
    let state = b.proposal(&back.id).await.state;
    assert!(
        matches!(state, ProposalState::Ineligible { .. }),
        "{state:?}"
    );
}

/// The rows of a conflict are values of a database too, so they are not kept for longer.
#[tokio::test]
async fn a_conflict_keeps_its_rows_no_longer_than_old_values_are_kept() {
    let b = Bench::new().await;
    let draft = b.draft(LOCAL, DISABLE).await;
    let preview = preview_id(&b.preview(&draft).await.unwrap().proposal);
    b.sql(LOCAL, "UPDATE accounts SET note = 'mine' WHERE id = 118");
    b.approve(&draft.id, &preview).await.unwrap();
    let ProposalState::Conflict { summary, rows } = b.proposal(&draft.id).await.state else {
        panic!()
    };
    assert_eq!(rows.len(), 1);
    let b = b.restart_later(6).await;
    let ProposalState::Conflict { rows, .. } = b.proposal(&draft.id).await.state else {
        panic!()
    };
    assert_eq!(rows.len(), 1);
    let b = b.restart_later(2).await;
    assert_eq!(
        b.proposal(&draft.id).await.state,
        ProposalState::Conflict {
            summary,
            rows: Vec::new()
        }
    );
    // It can still be looked up again and made.
    assert_eq!(receipt(&b.apply(&draft).await).rows, 3);
}

#[tokio::test]
async fn a_revert_does_not_write_a_column_that_was_restricted_since() {
    let b = Bench::new().await;
    let first = receipt(&b.apply(&b.draft(LOCAL, DISABLE).await).await);
    let changed = b.rows(LOCAL);
    let restricted = ConnectionSeed {
        restricted_columns: vec![("accounts".into(), "status".into())],
        ..seed(LOCAL, Environment::Local, false)
    };
    b.h.service.update_connection(restricted).await.unwrap();
    let back = b.revert(&first.id).await.unwrap();
    let ProposalState::Ineligible { reason } = b.preview(&back).await.unwrap().proposal.state
    else {
        panic!()
    };
    assert_eq!(
        reason,
        "status is a restricted column. Mirno does not change it."
    );
    assert_eq!(b.rows(LOCAL), changed);
}

impl Bench {
    /// The clock of a test starts anew with the service, so the stored times are moved back.
    async fn restart_later(self, days: i64) -> Self {
        let raw = Sqlite::open(self.h.dir.join("mirno.sqlite3")).unwrap();
        for (table, column) in [("recoveries", "expires_at"), ("proposals", "created_at")] {
            let sql = format!(
                "UPDATE {table} SET {column} = strftime('%Y-%m-%dT%H:%M:%fZ', {column}, ?1)"
            );
            raw.execute(&sql, [format!("-{days} days")]).unwrap();
        }
        drop(raw);
        self.restart().await
    }
}

#[tokio::test]
async fn values_of_rows_reach_neither_the_metadata_file_nor_the_audit_trail() {
    let b = Bench::new().await;
    let text = format!("UPDATE accounts SET note = '{NOTE}-new' WHERE id = 104");
    b.apply(&b.draft(LOCAL, &text).await).await;
    let events = format!("{:?}", b.h.service.audit_events().await.unwrap());
    assert!(events.contains("committed") && events.contains("previewed"));
    assert!(!events.contains(NOTE));
    let files: Vec<PathBuf> = std::fs::read_dir(&b.h.dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.is_file())
        .collect();
    assert!(files.len() > 1);
    for path in files {
        let bytes = std::fs::read(&path).unwrap();
        let found = bytes
            .windows(NOTE.len())
            .any(|part| part == NOTE.as_bytes());
        assert!(!found, "{}", path.display());
    }
}

/// Without a place for the way back nothing is changed, and the connection says so.
#[tokio::test]
async fn nothing_is_changed_while_mirno_cannot_keep_its_own_file_encrypted() {
    let b = Bench::new().await;
    b.h.secrets.set_unavailable(true);
    let b = b.restart().await;
    let before = b.rows(LOCAL);
    let connect = Request::Connect {
        connection_id: LOCAL.into(),
    };
    let Response::Connect { connection } = b.h.req(connect).await.unwrap() else {
        panic!()
    };
    let reason = connection.capabilities.recovery.reason().unwrap();
    assert!(reason.contains("encrypted"), "{reason}");
    let draft = b.draft(LOCAL, DISABLE).await;
    let subject = b.preview(&draft).await.unwrap();
    assert!(matches!(
        subject.proposal.state,
        ProposalState::Ineligible { .. }
    ));
    assert_eq!(b.rows(LOCAL), before);
}

/// An agent can write a draft. Nothing it holds leads to a review, an approval or a receipt.
#[tokio::test]
async fn an_agent_drafts_and_a_person_applies() {
    let b = Bench::new().await;
    let thread = b.h.thread().await;
    let host = b.h.service.tool_host(b.h.agent_actor(&thread));
    let output = host
        .call(ToolCall::ProposeChange {
            connection_id: LOCAL.into(),
            title: "Disable the test accounts".into(),
            intent: "They are not used.".into(),
            sql: DISABLE.into(),
        })
        .await
        .unwrap();
    assert!(output.text.contains("Only a person"), "{}", output.text);
    let Some(ToolView::Proposal { proposal_id, .. }) = output.view else {
        panic!()
    };
    let draft = b.proposal(&proposal_id).await;
    assert!(matches!(draft.actor, Actor::Agent { .. }));
    assert_eq!(receipt(&b.apply(&draft).await).rows, 3);
}

async fn ask_review(b: &Bench, proposal: &Proposal) -> Result<bool, ServiceError> {
    let request = Request::OpenReview {
        proposal_id: proposal.id.clone(),
    };
    match b.h.req(request).await? {
        Response::OpenReview { window } => Ok(window),
        other => panic!("{other:?}"),
    }
}

const DISABLE_ONE: &str = "UPDATE accounts SET status = 'inactive' WHERE id = 104";

#[tokio::test]
async fn only_production_is_reviewed_in_a_window_of_its_own() {
    let b = Bench::new().await;
    let live = b.draft(PROD, DISABLE_ONE).await;
    assert!(ask_review(&b, &live).await.unwrap());
    assert_eq!(b.proposal(&live.id).await.state, ProposalState::Draft);
    assert_eq!(*b.h.setup_host.reviews.lock().unwrap(), [live.id]);
    assert!(b.h.confirm.changes.lock().unwrap().is_empty());

    for connection in [LOCAL, SANDBOX] {
        let draft = b.draft(connection, DISABLE_ONE).await;
        assert!(!ask_review(&b, &draft).await.unwrap());
        assert!(matches!(
            b.proposal(&draft.id).await.state,
            ProposalState::Committed { .. }
        ));
        assert!(b.rows(connection)[0].contains("'inactive'"));
    }
    assert_eq!(b.h.setup_host.reviews.lock().unwrap().len(), 1);
    assert_eq!(b.h.confirm.changes.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn without_a_window_the_dialog_still_decides_and_has_the_warnings() {
    let b = Bench::new().await;
    b.h.confirm.allow_changes.store(false, Ordering::SeqCst);
    let before = b.rows(LOCAL);
    let all = b
        .draft(LOCAL, "UPDATE accounts SET status = 'inactive'")
        .await;
    assert!(!ask_review(&b, &all).await.unwrap());
    assert_eq!(b.rows(LOCAL), before);
    // What was read stays with the change, so its tab can show it.
    let state = b.proposal(&all.id).await.state;
    assert!(
        matches!(state, ProposalState::Previewed { .. }),
        "{state:?}"
    );
    let asked = b.h.confirm.changes.lock().unwrap().remove(0);
    assert_eq!(asked.rows.len(), 3);
    assert_eq!(asked.reviewed_in, ReviewedIn::MainWindow);
    assert!(
        asked.warnings[0].contains("every row"),
        "{:?}",
        asked.warnings
    );

    // A change that cannot be made never gets as far as a question.
    let keyless = b.draft(LOCAL, "UPDATE keyless SET a = 'y'").await;
    assert!(!ask_review(&b, &keyless).await.unwrap());
    assert!(matches!(
        b.proposal(&keyless.id).await.state,
        ProposalState::Ineligible { .. }
    ));
    assert!(b.h.confirm.changes.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_second_request_does_not_end_the_preview_an_open_dialog_is_about() {
    let b = Bench::new().await;
    let draft = b.draft(LOCAL, DISABLE_ONE).await;
    let second = Arc::new(Mutex::new(None));
    let (main, _events) = b.h.service.open_session();
    let (id, seen) = (draft.id.clone(), Arc::clone(&second));
    *b.h.confirm.meanwhile.lock().unwrap() = Some(Box::new(move || {
        Box::pin(async move {
            let envelope = RequestEnvelope {
                protocol: PROTOCOL_VERSION,
                request_id: "r".into(),
                request: Request::OpenReview { proposal_id: id },
            };
            if let Outcome::Error { error } = main.handle(envelope).await.outcome {
                *seen.lock().unwrap() = Some(error.code);
            }
        })
    }));
    assert!(!ask_review(&b, &draft).await.unwrap());
    assert_eq!(*second.lock().unwrap(), Some(ErrorCode::Busy));
    assert!(b.rows(LOCAL)[0].contains("'inactive'"));
}

#[tokio::test]
async fn a_host_whose_dialog_shows_nothing_keeps_the_window_everywhere() {
    let b = Bench::new().await;
    b.h.confirm.shows_changes.store(false, Ordering::SeqCst);
    let before = b.rows(LOCAL);
    let draft = b.draft(LOCAL, DISABLE_ONE).await;
    assert!(ask_review(&b, &draft).await.unwrap());
    assert_eq!(b.rows(LOCAL), before);
    assert_eq!(b.proposal(&draft.id).await.state, ProposalState::Draft);
    assert!(b.h.confirm.changes.lock().unwrap().is_empty());
}
