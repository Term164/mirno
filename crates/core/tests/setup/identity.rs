//! Which database a connection was learned to be, and when it is learned again.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;
use std::time::Duration;

#[tokio::test]
async fn the_learned_identity_survives_a_new_policy_version() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    assert_eq!(run_to_end(&h, &artifact.id).await, None);
    tokio::time::sleep(Duration::from_millis(300)).await;
    // The connection was last used by a build with older rules.
    let file = files_under(&h.dir)
        .into_iter()
        .find(|f| f.extension().is_some_and(|e| e == "sqlite3"))
        .unwrap();
    let raw = rusqlite::Connection::open(file).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    let touched = raw
        .execute(
            "UPDATE connections SET policy_version = 0 WHERE id = ?1",
            [c.id.as_str()],
        )
        .unwrap();
    assert_eq!(touched, 1);
    drop(raw);
    *db.fingerprint.lock().unwrap() = "fp-impostor".into();
    let h = h.restart().await;
    let now = connections_of(&h, &p).await.remove(0);
    assert_eq!(now.revision, c.revision + 1);
    let fresh = h.artifact(&c.id.to_string()).await;
    assert_eq!(
        run_to_end(&h, &fresh.id).await,
        Some(ErrorCode::IdentityMismatch)
    );
}

#[tokio::test]
async fn the_learned_identity_survives_changes_that_are_not_a_new_endpoint() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    let other = add_server(&h, "db.test:5433");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    assert_eq!(run_to_end(&h, &artifact.id).await, None);
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Something else now answers at the address.
    *db.fingerprint.lock().unwrap() = "fp-impostor".into();
    // Environment, password and restricted columns each keep the identity, so it stays blocked.
    let mut current = c.clone();
    let steps: Vec<Step> = vec![
        (
            "environment",
            Box::new(|d| d.environment = Environment::Sandbox),
            keep(),
        ),
        ("password", Box::new(|_| {}), password("new-pw")),
        (
            "restricted",
            Box::new(|d| {
                d.restricted_columns = vec![RestrictedColumn {
                    table: "t".into(),
                    column: "c".into(),
                }]
            }),
            keep(),
        ),
    ];
    for (what, change, secrets) in steps {
        let (stored, _) = load(&h, &current.id).await;
        let mut d = edit(&current, draft(&p, "A"));
        d.environment = stored.environment;
        d.restricted_columns = stored.restricted_columns.clone();
        change(&mut d);
        let (next, _, changed) = save(&h, d, secrets).await.unwrap();
        assert!(changed, "{what}");
        let fresh = h.artifact(&next.id.to_string()).await;
        assert_eq!(
            run_to_end(&h, &fresh.id).await,
            Some(ErrorCode::IdentityMismatch),
            "{what}"
        );
        current = next;
    }
    // A new endpoint learns its identity again, and the window is told so.
    let mut moved = edit(&current, draft_at(&p, "A", 5433));
    let (stored, _) = load(&h, &current.id).await;
    moved.environment = stored.environment;
    let (c2, _, changed) = save(&h, moved, password("pw3")).await.unwrap();
    assert!(changed);
    let fresh = h.artifact(&c2.id.to_string()).await;
    assert_eq!(run_to_end(&h, &fresh.id).await, None);
    drop(other);
}

#[tokio::test]
async fn a_save_says_whether_the_identity_was_kept_or_will_be_learned_again() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    add_server(&h, "db.test:5433");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    assert_eq!(run_to_end(&h, &artifact.id).await, None);
    tokio::time::sleep(Duration::from_millis(300)).await;
    let identity = |response: SetupResponse| match response {
        SetupResponse::SaveDraft { identity, .. } => identity,
        other => panic!("{other:?}"),
    };
    let mut d = edit(&c, draft(&p, "A"));
    d.environment = Environment::Sandbox;
    let kept = identity(
        call(
            &h,
            SetupRequest::SaveDraft {
                draft: d,
                secrets: keep(),
                accept_database: None,
                keep_secrets_for_session_only: false,
            },
        )
        .await
        .unwrap(),
    );
    assert_eq!(kept, IdentityFinding::Same);
    let (now, _) = load(&h, &c.id).await;
    let mut moved = edit(
        &Connection {
            revision: c.revision + 1,
            ..c.clone()
        },
        draft_at(&p, "A", 5433),
    );
    moved.base_revision = now.base_revision;
    moved.environment = Environment::Sandbox;
    let learned = identity(
        call(
            &h,
            SetupRequest::SaveDraft {
                draft: moved,
                secrets: password("x"),
                accept_database: None,
                keep_secrets_for_session_only: false,
            },
        )
        .await
        .unwrap(),
    );
    assert_eq!(learned, IdentityFinding::WillBeLearned);
}

#[tokio::test]
async fn a_different_database_after_an_endpoint_change_needs_explicit_acceptance() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let other = add_server(&h, "db.test:5433");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), keep()).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    h.run(&artifact.id, "select id from accounts")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Unchanged endpoint, same database.
    let report = check(&h, edit(&c, draft(&p, "A")), keep()).await;
    assert_eq!(report.identity, IdentityFinding::Same);
    // The server behind the address is replaced: the check says so, and a run stays blocked.
    *other.fingerprint.lock().unwrap() = "fp-replaced".into();
    let mut moved = edit(&c, draft(&p, "A"));
    if let DraftEndpoint::Postgres { server } = &mut moved.endpoint {
        server.port = 5433;
    }
    let report = check(&h, moved.clone(), keep()).await;
    // A new endpoint learns its identity again.
    assert_eq!(report.identity, IdentityFinding::WillBeLearned);
    let (c2, _, changed) = save(&h, moved, keep()).await.unwrap();
    assert!(changed);
    let artifact = h.artifact(&c2.id.to_string()).await;
    h.run(&artifact.id, "select id from accounts")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(300)).await;
    *other.fingerprint.lock().unwrap() = "fp-impostor".into();
    let report = check(&h, edit(&c2, draft_at(&p, "A", 5433)), keep()).await;
    assert_eq!(report.identity, IdentityFinding::Different);
    // Until the person accepts it, the connection stays blocked.
    let blocked = run_to_end(&h, &artifact.id).await;
    assert_eq!(blocked, Some(ErrorCode::IdentityMismatch));
    // The person can accept the new database as its own field in the save request.
    let token = report
        .identity_token
        .clone()
        .expect("the report names the database");
    let (c3, _, changed) = save_with(
        &h,
        edit(&c2, draft_at(&p, "A", 5433)),
        keep(),
        Some(&token),
        false,
    )
    .await
    .unwrap();
    assert!(changed);
    assert_eq!(c3.revision, c2.revision + 1);
    let artifact = h.artifact(&c3.id.to_string()).await;
    assert_eq!(run_to_end(&h, &artifact.id).await, None);
}

#[tokio::test]
async fn accepting_another_database_binds_to_the_one_the_report_showed() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let other = add_server(&h, "db.test:5433");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft_at(&p, "A", 5433), keep()).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    assert_eq!(run_to_end(&h, &artifact.id).await, None);
    tokio::time::sleep(Duration::from_millis(300)).await;
    // Another database answers, and the check shows which one.
    *other.fingerprint.lock().unwrap() = "fp-shown".into();
    let report = check(&h, edit(&c, draft_at(&p, "A", 5433)), keep()).await;
    assert_eq!(report.identity, IdentityFinding::Different);
    let shown = report.identity_token.clone().expect("a token");
    assert!(!format!("{report:?}").contains("fp-shown") || shown == "fp-shown");
    // A third database answers before the person saves. The acceptance names the shown one.
    *other.fingerprint.lock().unwrap() = "fp-third".into();
    let saved = call(
        &h,
        SetupRequest::SaveDraft {
            draft: edit(&c, draft_at(&p, "A", 5433)),
            secrets: keep(),
            accept_database: Some(shown.clone()),
            keep_secrets_for_session_only: false,
        },
    )
    .await
    .unwrap();
    let SetupResponse::SaveDraft {
        connection,
        identity,
        ..
    } = saved
    else {
        panic!()
    };
    assert_eq!(identity, IdentityFinding::Same);
    let artifact = h.artifact(&connection.id.to_string()).await;
    // The third one is refused as usual, the accepted one is let in.
    assert_eq!(
        run_to_end(&h, &artifact.id).await,
        Some(ErrorCode::IdentityMismatch)
    );
    *other.fingerprint.lock().unwrap() = "fp-shown".into();
    assert_eq!(run_to_end(&h, &artifact.id).await, None);
    // The same token again changes nothing and moves nothing.
    let (_, _, changed) = save_with(
        &h,
        edit(&connection, draft_at(&p, "A", 5433)),
        keep(),
        Some(&shown),
        false,
    )
    .await
    .unwrap();
    assert!(!changed);
}
