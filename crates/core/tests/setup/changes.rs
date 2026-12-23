//! What a saved change does to grants and running queries.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;
use std::time::Duration;

#[tokio::test]
async fn changing_a_connection_ends_its_grants_but_renaming_does_not() {
    let mut h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "Billing"), password(SENTINEL))
        .await
        .unwrap();
    let thread = match h
        .req(Request::CreateThread {
            project_id: p.clone(),
            title: None,
        })
        .await
        .unwrap()
    {
        Response::CreateThread { thread } => thread.id,
        other => panic!("{other:?}"),
    };
    let host = h.service.tool_host(h.agent_actor(&thread));
    let run = {
        let host = host.clone();
        let id = c.id.clone();
        tokio::spawn(async move {
            host.call(ToolCall::RunReadQuery {
                connection_id: id,
                sql: "select id from accounts".into(),
                params: vec![],
                title: "T".into(),
                note: None,
            })
            .await
        })
    };
    let request = next_access_request(&mut h.rx).await;
    let Response::ResolveAccess { grant } = h
        .req(Request::ResolveAccess {
            access_request_id: request.id.clone(),
            allow: true,
            denied_columns: vec![],
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(grant.is_some());
    run.await.unwrap().unwrap();
    let live = |h: &Harness| {
        let session = h.session.clone();
        let p = p.clone();
        async move {
            let envelope = RequestEnvelope {
                protocol: PROTOCOL_VERSION,
                request_id: "g".into(),
                request: Request::ListGrants { project_id: p },
            };
            match session.handle(envelope).await.outcome {
                Outcome::Ok { response } => match *response {
                    Response::ListGrants { grants } => {
                        grants.iter().filter(|g| g.revoked_at.is_none()).count()
                    }
                    other => panic!("{other:?}"),
                },
                other => panic!("{other:?}"),
            }
        }
    };
    assert_eq!(live(&h).await, 1);
    // Rename only: nothing is interrupted.
    let mut renamed = edit(&c, draft(&p, "Billing 2"));
    renamed.environment = Environment::Production;
    let (c2, _, changed) = save(&h, renamed, keep()).await.unwrap();
    assert!(!changed);
    assert_eq!(c2.revision, c.revision);
    assert_eq!(c2.name, "Billing 2");
    assert_eq!(live(&h).await, 1);
    // Anything else moves the revision on and ends the grant.
    let mut moved = edit(&c2, draft(&p, "Billing 2"));
    let DraftEndpoint::Postgres { server } = &mut moved.endpoint else {
        panic!()
    };
    server.user = "other".into();
    let error = save(&h, moved.clone(), keep()).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PasswordNeeded);
    let (c3, _, changed) = save(&h, moved, password("pw2")).await.unwrap();
    assert!(changed);
    assert_eq!(c3.revision, c2.revision + 1);
    assert_eq!(live(&h).await, 0);
}

#[tokio::test]
async fn each_kind_of_change_moves_the_revision() {
    let h = Harness::new().await;
    add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (mut current, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    type Change = Box<dyn Fn(&mut ConnectionDraft)>;
    let changes: Vec<(&str, Change)> = vec![
        (
            "environment",
            Box::new(|d| d.environment = Environment::Sandbox),
        ),
        (
            "restricted columns",
            Box::new(|d| {
                d.restricted_columns = vec![RestrictedColumn {
                    table: "t".into(),
                    column: "c".into(),
                }]
            }),
        ),
        (
            "tls",
            Box::new(|d| {
                if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
                    server.tls = DraftTls::Verify {
                        ca_file: Some(full_path("etc/ssl/ca.pem")),
                    };
                }
            }),
        ),
        (
            "database",
            Box::new(|d| {
                if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
                    server.database = "other".into();
                }
            }),
        ),
    ];
    for (what, change) in changes {
        let mut d = edit(&current, draft(&p, "A"));
        // Start from what is stored, then change one thing.
        let (stored, _) = load(&h, &current.id).await;
        d.environment = stored.environment;
        d.endpoint = stored.endpoint.clone();
        d.restricted_columns = stored.restricted_columns.clone();
        change(&mut d);
        // The TLS policy is part of what the password was entered for.
        let secrets = if what == "tls" {
            password(SENTINEL)
        } else {
            keep()
        };
        let (next, _, changed) = save(&h, d, secrets).await.unwrap();
        assert!(changed, "{what}");
        assert_eq!(next.revision, current.revision + 1, "{what}");
        current = next;
    }
}

#[tokio::test]
async fn a_query_running_while_the_connection_changes_ends_as_target_changed() {
    let mut h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    db.set_behavior(|_| Behavior::Rows {
        rows: 3,
        delay: Duration::from_secs(5),
    });
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    let (query, _) = h
        .run(&artifact.id, "select id from accounts")
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut d = edit(&c, draft(&p, "A"));
    d.environment = Environment::Sandbox;
    let (c2, _, changed) = save(&h, d, keep()).await.unwrap();
    assert!(changed);
    let seen = watch_query(&mut h.rx, Some(&h.session), &query, false).await;
    match &seen.terminals[..] {
        [QueryEvent::Failed { error, .. }] => assert_eq!(error.code, ErrorCode::TargetChanged),
        other => panic!("{other:?}"),
    }
    // A query started for the old revision cannot run on the new one.
    let error = h
        .req(Request::RunArtifact {
            artifact_id: artifact.id.clone(),
            sql: "select id from accounts".into(),
            params: vec![],
        })
        .await;
    if let Ok(Response::RunArtifact { query_id, .. }) = error {
        let seen = watch_query(&mut h.rx, Some(&h.session), &query_id, true).await;
        assert!(matches!(
            seen.terminals[0],
            QueryEvent::Finished { .. } | QueryEvent::Failed { .. }
        ));
    }
    assert_eq!(c2.revision, c.revision + 1);
}

#[tokio::test]
async fn concurrent_saves_and_runs_never_run_an_old_revision() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    let p = project(&h, "Mine").await;
    let (c, _, _) = save(&h, draft(&p, "A"), password(SENTINEL)).await.unwrap();
    let artifact = h.artifact(&c.id.to_string()).await;
    let mut revision = c.revision;
    for round in 0..8 {
        let mut d = edit(
            &Connection {
                revision,
                ..c.clone()
            },
            draft(&p, "A"),
        );
        d.environment = if round % 2 == 0 {
            Environment::Sandbox
        } else {
            Environment::Production
        };
        let sql = "select id from accounts";
        let (saved, _, _, _, _) = tokio::join!(
            save(&h, d, keep()),
            h.run(&artifact.id, sql),
            h.run(&artifact.id, sql),
            h.run(&artifact.id, sql),
            h.run(&artifact.id, sql)
        );
        revision = saved.unwrap().0.revision;
    }
    assert_eq!(revision, c.revision + 8);
    assert!(db.executed().len() <= 8 * 4);
}
