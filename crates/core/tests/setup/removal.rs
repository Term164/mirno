//! Removing a connection, lowering its protection, and what cannot be edited.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;
use mirno_core::{SecretKey, SecretKind, SecretStore};
use std::sync::atomic::Ordering;
use std::time::Duration;

#[tokio::test]
async fn removal_needs_a_native_confirmation_and_keeps_history_readable() {
    let mut h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    h.confirm.allow_changes.store(false, Ordering::SeqCst);
    let error = call(
        &h,
        SetupRequest::RemoveConnection {
            connection_id: c.id.clone(),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert_eq!(h.secrets.len(), 1);
    assert_eq!(h.confirm.removals.lock().unwrap().len(), 1);
    assert!(!format!("{:?}", h.confirm.removals.lock().unwrap()).contains("reader"));
    h.confirm.allow_changes.store(true, Ordering::SeqCst);
    while h.rx.try_recv().is_ok() {}
    call(
        &h,
        SetupRequest::RemoveConnection {
            connection_id: c.id.clone(),
        },
    )
    .await
    .unwrap();
    assert!(h.secrets.is_empty());
    let mut saw = false;
    while let Ok(event) = h.rx.try_recv() {
        saw |= matches!(event, ServiceEvent::ConnectionRemoved { ref connection_id } if *connection_id == c.id);
    }
    assert!(saw);
    let error = h
        .run(&artifact.id, "select id from accounts")
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::TargetChanged);
    assert!(
        h.req(Request::GetArtifact {
            artifact_id: artifact.id.clone()
        })
        .await
        .is_ok()
    );
    // It stays gone after a restart.
    let h = h.restart().await;
    let error = call(
        &h,
        SetupRequest::LoadDraft {
            project_id: None,
            connection_id: Some(c.id.clone()),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::TargetChanged);
    assert_no_secret_on_disk(&h.dir);
}

#[tokio::test]
async fn a_removal_that_cannot_be_saved_keeps_the_stored_login() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let raw = rusqlite::Connection::open(h.dir.join("mirno.sqlite3")).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    raw.execute_batch(
        "CREATE TRIGGER full_disk BEFORE UPDATE OF removed_at ON connections \
         BEGIN SELECT RAISE(ABORT, 'full'); END;",
    )
    .unwrap();
    let remove = || {
        call(
            &h,
            SetupRequest::RemoveConnection {
                connection_id: c.id.clone(),
            },
        )
    };
    remove().await.unwrap_err();
    assert_eq!(load(&h, &c.id).await.1.password, SecretState::Stored);
    raw.execute_batch("DROP TRIGGER full_disk").unwrap();
    remove().await.unwrap();
    assert!(h.secrets.is_empty());
}

#[tokio::test]
async fn a_stored_removal_is_told_even_when_ending_its_grants_fails() {
    let mut h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), keep()).await.unwrap();
    let raw = rusqlite::Connection::open(h.dir.join("mirno.sqlite3")).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    raw.execute_batch("ALTER TABLE grants RENAME TO unreachable")
        .unwrap();
    while h.rx.try_recv().is_ok() {}
    call(
        &h,
        SetupRequest::RemoveConnection {
            connection_id: c.id.clone(),
        },
    )
    .await
    .unwrap();
    let mut told = false;
    while let Ok(event) = h.rx.try_recv() {
        told |= matches!(event, ServiceEvent::ConnectionRemoved { ref connection_id } if *connection_id == c.id);
    }
    assert!(told);
    let events = h.service.audit_events().await.unwrap();
    assert!(
        events.iter().any(|e| e.outcome.contains("removed")),
        "{events:?}"
    );
}

#[tokio::test]
async fn a_login_that_should_be_gone_is_removed_at_the_next_start() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), keep()).await.unwrap();
    // What is left when the credential store fails while an old entry is being deleted.
    h.secrets
        .set(
            &SecretKey::new(&c.id, SecretKind::Password),
            &SecretText::new("left behind".to_owned()),
        )
        .unwrap();
    let h = h.restart().await;
    assert!(h.secrets.is_empty());
}

/// A connection whose password was cleared while the store was locked, so the entry stayed.
async fn with_a_leftover_login(h: &Harness) -> ConnectionId {
    add_server(h, "db.test:5432");
    let p = project(h, "Mine").await;
    let (c, _, _) = save(h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    h.secrets.set_unavailable(true);
    let mut none = keep();
    none.password = SecretChange::Clear;
    save(h, edit(&c, draft(&p, "A")), none).await.unwrap();
    c.id
}

#[tokio::test]
async fn a_removal_takes_a_login_that_a_locked_store_left_behind() {
    let h = Harness::new().await;
    let connection_id = with_a_leftover_login(&h).await;
    h.secrets.set_unavailable(false);
    assert_eq!(h.secrets.len(), 1);
    call(&h, SetupRequest::RemoveConnection { connection_id })
        .await
        .unwrap();
    assert!(h.secrets.is_empty());
}

#[tokio::test]
async fn a_login_left_by_a_removed_connection_goes_at_the_next_start() {
    let h = Harness::new().await;
    let connection_id = with_a_leftover_login(&h).await;
    call(&h, SetupRequest::RemoveConnection { connection_id })
        .await
        .unwrap();
    h.secrets.set_unavailable(false);
    assert_eq!(h.secrets.len(), 1);
    let h = h.restart().await;
    wait_until("the login is gone", async || h.secrets.is_empty()).await;
}

#[tokio::test]
async fn an_edit_must_say_which_revision_it_was_made_from() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), keep()).await.unwrap();
    let mut late = edit(&c, draft(&p, "Renamed"));
    late.base_revision = None;
    assert_eq!(
        save(&h, late, keep()).await.unwrap_err().code,
        ErrorCode::Conflict
    );
}

#[tokio::test]
async fn a_taken_name_is_not_a_changed_revision() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), keep()).await.unwrap();
    let taken = save(&h, draft(&p, "a"), keep()).await.unwrap_err();
    assert_eq!(taken.code, ErrorCode::NameTaken);
    let mut late = edit(&c, draft(&p, "B"));
    late.base_revision = Some(c.revision + 7);
    let moved = save(&h, late, keep()).await.unwrap_err();
    assert_eq!(moved.code, ErrorCode::Conflict);
}

#[tokio::test]
async fn lowering_protection_needs_a_native_confirmation() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), keep()).await.unwrap();
    h.confirm.allow_changes.store(false, Ordering::SeqCst);
    let mut lowered = edit(&c, draft(&p, "A"));
    lowered.environment = Environment::Local;
    let error = save(&h, lowered.clone(), keep()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert_eq!(h.confirm.lowerings.lock().unwrap().len(), 1);
    let (after, _) = load(&h, &c.id).await;
    assert_eq!(after.environment, Environment::Production);
    // Raising protection and moving between unprotected classes ask nothing.
    let mut other = edit(&c, draft(&p, "A"));
    other.environment = Environment::Unclassified;
    save(&h, other, keep()).await.unwrap();
    assert_eq!(h.confirm.lowerings.lock().unwrap().len(), 1);
    h.confirm.allow_changes.store(true, Ordering::SeqCst);
    let (now, _) = load(&h, &c.id).await;
    let mut lowered = edit(
        &Connection {
            revision: c.revision + 1,
            ..c.clone()
        },
        draft(&p, "A"),
    );
    lowered.base_revision = now.base_revision;
    lowered.environment = Environment::Local;
    save(&h, lowered, keep()).await.unwrap();
    let (after, _) = load(&h, &c.id).await;
    assert_eq!(after.environment, Environment::Local);
}

#[tokio::test]
async fn sample_connections_and_projects_cannot_be_edited_removed_or_extended() {
    let h = Harness::new().await;
    for id in [LOCAL, PROD] {
        let error = call(
            &h,
            SetupRequest::LoadDraft {
                project_id: None,
                connection_id: Some(id.into()),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::PermissionDenied);
        let error = call(
            &h,
            SetupRequest::RemoveConnection {
                connection_id: id.into(),
            },
        )
        .await
        .unwrap_err();
        assert_eq!(error.code, ErrorCode::PermissionDenied);
    }
    assert_eq!(h.confirm.removals.lock().unwrap().len(), 0);
    let sample: ProjectId = PROJECT.into();
    let error = save(&h, draft(&sample, "Mine"), keep()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    let error = call(
        &h,
        SetupRequest::RenameProject {
            project_id: sample,
            name: "Else".into(),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    // A user connection cannot take a sample connection's id.
    let p = project(&h, "Mine").await;
    let mut d = draft(&p, "A");
    d.connection_id = Some(PROD.into());
    assert!(save(&h, d, keep()).await.is_err());
}

#[tokio::test]
async fn project_names_are_unique_and_renamable() {
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    let error = call(
        &h,
        SetupRequest::CreateProject {
            name: "mine".into(),
        },
    )
    .await
    .unwrap_err();
    assert_eq!(error.code, ErrorCode::NameTaken);
    let SetupResponse::RenameProject { project } = call(
        &h,
        SetupRequest::RenameProject {
            project_id: p,
            name: "Ours".into(),
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    assert_eq!(project.name, "Ours");
}

/// A paired program could otherwise tell a removed connection of another project from one that
/// never was.
#[cfg(unix)]
#[tokio::test]
async fn a_program_is_not_told_that_a_connection_was_removed() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let elsewhere = project(&h, "Mine").await;
    let (gone, _, _) = save(&h, draft(&elsewhere, "A"), password(SENTINEL))
        .await
        .unwrap();
    let connection_id = gone.id.clone();
    call(&h, SetupRequest::RemoveConnection { connection_id })
        .await
        .unwrap();
    let pairing = Request::PairClient {
        project_id: PROJECT.into(),
        name: "Editor".into(),
    };
    let Response::PairClient { client } = h.req(pairing).await.unwrap() else {
        panic!()
    };
    let host = h.service.open_client(&client.id).await.unwrap();
    let mut answers = Vec::new();
    for connection_id in [gone.id, OTHER.into(), "con_never".into()] {
        let query = String::new();
        let search = ToolCall::SearchSchema {
            connection_id,
            query,
        };
        answers.push(host.call(search).await.unwrap_err());
    }
    assert_eq!(answers[0].code, ErrorCode::NotFound);
    assert!(answers.iter().all(|answer| *answer == answers[0]));
}

#[tokio::test]
async fn the_review_of_a_change_whose_connection_was_removed_opens_its_window() {
    let h = Harness::new().await;
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let request = Request::DraftChange {
        connection_id: c.id.clone(),
        title: "Disable one".into(),
        sql: "UPDATE accounts SET status = 'inactive' WHERE id = 104".into(),
    };
    let Response::DraftChange { proposal } = h.req(request).await.unwrap() else {
        panic!()
    };
    let removal = SetupRequest::RemoveConnection {
        connection_id: c.id.clone(),
    };
    call(&h, removal).await.unwrap();
    // Nothing says any more what kind of connection it was, so it gets the careful way.
    let request = Request::OpenReview {
        proposal_id: proposal.id.clone(),
    };
    let Response::OpenReview { window } = h.req(request).await.unwrap() else {
        panic!()
    };
    assert!(window);
    assert_eq!(*h.setup_host.reviews.lock().unwrap(), [proposal.id]);
}
