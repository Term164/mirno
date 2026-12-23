#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    reason = "tests"
)]
//! Trying a change for production on a dump first: the dump is all it writes to, and whatever
//! comes of it approves nothing.

mod common;

use common::*;
use mirno_contracts::*;
use mirno_core::ConnectionSeed;
use std::sync::atomic::Ordering;

const DISABLE: &str = "UPDATE accounts SET status = 'inactive' WHERE id IN (104, 118, 203)";

async fn bench() -> Bench {
    let b = Bench::new().await;
    b.add_dump().await;
    b
}

fn compared(subject: &ReviewSubject) -> Option<RowsCompared> {
    let [test] = subject.tests.as_slice() else {
        panic!("{:?}", subject.tests)
    };
    test.compared
}

fn reason(subject: &ReviewSubject) -> &str {
    match &subject.proposal.state {
        ProposalState::Ineligible { reason } => reason,
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_test_changes_the_dump_and_production_needs_a_fresh_preview_and_its_own_approval() {
    let b = bench().await;
    let original = b.rows(PROD);
    let draft = b.draft(PROD, DISABLE).await;
    let subject = b.preview(&draft).await.unwrap();
    assert_eq!(subject.dumps.len(), 1);
    assert_eq!(subject.dumps[0].id, DUMP.into());
    assert!(subject.tests.is_empty() && subject.meant_for.is_none());
    let first = preview_id(&subject.proposal);

    let test = b.test_on(&draft.id, DUMP).await.unwrap();
    assert_eq!(test.state, ProposalState::Draft);
    assert_eq!(test.target.connection_id, DUMP.into());
    assert_eq!(test.proposed_sql, draft.proposed_sql);
    let test_of = test.test_of.clone().unwrap();
    assert_eq!(test_of.proposal_id, draft.id);
    assert_eq!(test_of.snapshot_at.as_deref(), Some(SNAPSHOT));
    // The preview from before the test is over.
    assert_eq!(b.proposal(&draft.id).await.state, ProposalState::Expired);
    let error = b.approve(&draft.id, &first).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PreviewExpired);

    let subject = b.apply(&test).await;
    assert_eq!(subject.meant_for.as_deref(), Some(PROD));
    assert!(subject.dumps.is_empty());
    assert_eq!(receipt(&subject).target.connection_id, DUMP.into());
    assert_eq!(b.rows(PROD), original);
    assert_ne!(b.rows(DUMP), original);
    let prompt = b.h.confirm.changes.lock().unwrap()[0].clone();
    assert_eq!(prompt.environment, Environment::ProductionDump);

    // The receipt of the test is shown with the change. It does not make it approvable.
    let error = b.approve(&draft.id, &first).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PreviewExpired);
    let subject = b.preview(&draft).await.unwrap();
    let same = RowsCompared {
        same: 3,
        other_values: 0,
        only_here: 0,
        only_in_test: 0,
    };
    assert_eq!(compared(&subject), Some(same));
    assert_eq!(subject.tests[0].connection_name, DUMP);
    assert_eq!(b.rows(PROD), original);
    let (subject, approved) = b
        .approve(&draft.id, &preview_id(&subject.proposal))
        .await
        .unwrap();
    assert!(approved);
    assert_eq!(receipt(&subject).target.connection_id, PROD.into());
    assert_eq!(b.rows(PROD), b.rows(DUMP));
    assert_eq!(b.files.writers.load(Ordering::SeqCst), 2);
}

#[tokio::test]
async fn the_comparison_counts_rows_that_differ_also_after_the_test_was_reverted() {
    let b = bench().await;
    // In production 104 has the new status already, 118 has another old one and 400 is new.
    b.sql(
        PROD,
        "UPDATE accounts SET status = 'inactive' WHERE id = 104;
         UPDATE accounts SET status = 'locked' WHERE id = 118;
         INSERT INTO accounts VALUES (400, 'active', NULL, 'c5');",
    );
    let draft = b
        .draft(
            PROD,
            "UPDATE accounts SET status = 'inactive' WHERE status <> 'inactive'",
        )
        .await;
    let test = b.test_on(&draft.id, DUMP).await.unwrap();
    let done = receipt(&b.apply(&test).await);
    let expected = RowsCompared {
        same: 1,
        other_values: 1,
        only_here: 1,
        only_in_test: 1,
    };
    assert_eq!(compared(&b.preview(&draft).await.unwrap()), Some(expected));

    // The dump has the values now. A second try says so and does not hide the first.
    let again = b.test_on(&draft.id, DUMP).await.unwrap();
    assert_ne!(again.id, test.id);
    let subject = b.preview(&again).await.unwrap();
    assert!(matches!(
        subject.proposal.state,
        ProposalState::Ineligible { .. }
    ));
    let subject = b.preview(&draft).await.unwrap();
    let shown: Vec<_> = subject
        .tests
        .iter()
        .map(|t| t.proposal.id.clone())
        .collect();
    assert_eq!(shown, [again.id.clone(), test.id]);
    b.h.req(Request::DiscardProposal {
        proposal_id: again.id,
    })
    .await
    .unwrap();

    b.apply(&b.revert(&done.id).await.unwrap()).await;
    let subject = b.preview(&draft).await.unwrap();
    let shown = subject.tests[0].receipt.clone().unwrap();
    assert!(shown.reverted_by.is_some());
    assert_eq!(compared(&subject), Some(expected));

    // Without the values there is still the receipt.
    let revert = shown.reverted_by.unwrap();
    b.h.req(Request::ForgetRecovery { receipt_id: revert })
        .await
        .unwrap();
    let subject = b.preview(&draft).await.unwrap();
    assert_eq!(compared(&subject), None);
    assert_eq!(subject.tests[0].receipt.as_ref().unwrap().rows, 3);
}

#[tokio::test]
async fn a_dump_that_leads_to_production_is_found_before_anything_is_written() {
    let b = bench().await;
    let original = b.rows(PROD);
    let draft = b.draft(PROD, DISABLE).await;
    // The same path, and then a second name of the same file.
    std::fs::hard_link(b.files.path(PROD), b.files.path("second_name")).unwrap();
    for file in [PROD, "second_name"] {
        b.h.service
            .update_connection(dump_seed(file))
            .await
            .unwrap();
        let test = b.test_on(&draft.id, DUMP).await.unwrap();
        let subject = b.preview(&test).await.unwrap();
        assert!(reason(&subject).contains("cannot tell con_dump and con_prod apart"));
    }
    assert_eq!(b.rows(PROD), original);
    assert_eq!(b.files.writers.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_change_written_for_an_earlier_setup_of_production_is_not_tested() {
    let b = bench().await;
    let draft = b.draft(PROD, DISABLE).await;
    let test = b.test_on(&draft.id, DUMP).await.unwrap();
    // Production leads elsewhere now, and the dump leads to where the change was meant for.
    std::fs::copy(b.files.path(PROD), b.files.path("elsewhere")).unwrap();
    let moved = ConnectionSeed {
        connection_id: PROD.into(),
        name: PROD.into(),
        environment: Environment::Production,
        snapshot_at: None,
        ..dump_seed("elsewhere")
    };
    b.h.service.update_connection(moved).await.unwrap();
    let error = b.preview(&test).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::TargetChanged);
    let error = b.test_on(&draft.id, DUMP).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::TargetChanged);
    assert!(error.message.contains(PROD));
    assert_eq!(b.files.writers.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_test_also_ends_a_preview_that_is_still_being_looked_up() {
    let b = bench().await;
    let draft = b.draft(PROD, DISABLE).await;
    b.files.holds_look.store(true, Ordering::SeqCst);
    let (subject, ()) = tokio::join!(b.preview(&draft), async {
        b.files.held.notified().await;
        b.test_on(&draft.id, DUMP).await.unwrap();
        b.files.go_on.notify_one();
    });
    // The look came back after the test began, so what it found is not offered for approval.
    assert_eq!(subject.unwrap().proposal.state, ProposalState::Draft);
    assert_eq!(b.proposal(&draft.id).await.state, ProposalState::Draft);
    let subject = b.preview(&draft).await.unwrap();
    preview_id(&subject.proposal);
}

#[tokio::test]
async fn a_test_looks_nothing_up_when_production_cannot_be_compared_with_the_dump() {
    let b = bench().await;
    let draft = b.draft(PROD, DISABLE).await;
    let test = b.test_on(&draft.id, DUMP).await.unwrap();
    std::fs::remove_file(b.files.path(PROD)).unwrap();
    let error = b.preview(&test).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::ConnectionFailed);
    assert!(error.message.starts_with("Mirno first makes sure"));
    assert_eq!(b.proposal(&test.id).await.state, ProposalState::Draft);
}

#[tokio::test]
async fn an_open_test_is_used_again_and_a_discarded_one_is_not_shown() {
    let b = bench().await;
    let draft = b.draft(PROD, DISABLE).await;
    let test = b.test_on(&draft.id, DUMP).await.unwrap();
    assert_eq!(b.test_on(&draft.id, DUMP).await.unwrap().id, test.id);
    // The review window asks for the same thing and gets the same test.
    let request = ReviewRequest::TestOnDump {
        proposal_id: draft.id.clone(),
        connection_id: DUMP.into(),
    };
    let answer = b.h.review(request).await.unwrap();
    assert_eq!(
        answer,
        ReviewResponse::TestOnDump {
            proposal_id: test.id.clone()
        }
    );
    assert_eq!(b.preview(&draft).await.unwrap().tests.len(), 1);
    b.h.req(Request::DiscardProposal {
        proposal_id: test.id.clone(),
    })
    .await
    .unwrap();
    assert!(b.preview(&draft).await.unwrap().tests.is_empty());
    let next = b.test_on(&draft.id, DUMP).await.unwrap();
    assert_ne!(next.id, test.id);

    // The dump was set up again, so the open test is for one that is gone.
    let changed = ConnectionSeed {
        restricted_columns: vec![("accounts".into(), "note".into())],
        ..dump_seed(DUMP)
    };
    b.h.service.update_connection(changed).await.unwrap();
    let error = b.preview(&next).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::TargetChanged);
    assert!(error.message.contains("test it again"));
    assert_ne!(b.test_on(&draft.id, DUMP).await.unwrap().id, next.id);
}

#[tokio::test]
async fn only_an_open_change_for_production_can_be_tested_and_only_on_a_dump_of_its_project() {
    let b = bench().await;
    let draft = b.draft(PROD, DISABLE).await;
    for (connection, part) in [
        (SANDBOX, "Choose a production dump"),
        (PROD, "Choose a production dump"),
    ] {
        let error = b.test_on(&draft.id, connection).await.unwrap_err();
        assert!(error.message.contains(part), "{}", error.message);
    }
    b.h.service
        .update_connection(ConnectionSeed {
            connection_id: OTHER.into(),
            project_id: OTHER_PROJECT.into(),
            ..dump_seed(OTHER)
        })
        .await
        .unwrap();
    let error = b.test_on(&draft.id, OTHER).await.unwrap_err();
    assert!(error.message.contains("same project"));

    let local = b.draft(LOCAL, DISABLE).await;
    let error = b.test_on(&local.id, DUMP).await.unwrap_err();
    assert!(error.message.contains("Only a change for production"));
    assert!(b.preview(&local).await.unwrap().dumps.is_empty());
    // A test cannot be tested, and neither can a revert or a change that was made.
    let test = b.test_on(&draft.id, DUMP).await.unwrap();
    assert!(b.test_on(&test.id, DUMP).await.is_err());
    let done = receipt(&b.apply(&draft).await);
    let error = b.test_on(&draft.id, DUMP).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::Conflict);
    let back = b.revert(&done.id).await.unwrap();
    let error = b.test_on(&back.id, DUMP).await.unwrap_err();
    assert!(error.message.contains("A revert is only"));
}
