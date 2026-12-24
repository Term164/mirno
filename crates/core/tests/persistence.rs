#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]
mod common;
use common::*;
use mirno_contracts::*;
use mirno_core::{Service, ServiceConfig};
use std::time::Duration;

const SENTINEL_VALUE: &str = "SENTINEL-BOUND-VALUE-8842";
const SENTINEL_LITERAL: &str = "SENTINEL-LITERAL-7731";

async fn bound_artifact(h: &Harness, connection: &str) -> Artifact {
    let Response::CreateArtifact { artifact } = h
        .req(Request::CreateArtifact {
            connection_id: connection.into(),
            thread_id: None,
            title: "By country".into(),
            sql: "select id, name from events where id > ?".into(),
            params: vec![QueryParam {
                label: "min".into(),
                param_type: ColumnType::Text,
                value: Some(Cell::text(SENTINEL_VALUE)),
            }],
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    artifact
}

#[tokio::test]
async fn definitions_survive_a_restart_results_do_not_and_production_values_are_never_stored() {
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().to_path_buf();
    let (local_id, prod_id, thread_id, grant_id, secrets) = {
        let mut h = Harness::build(Some(path.clone()), |_| {}, false).await;
        let thread = h.thread().await;
        h.req(Request::UpdateThread {
            thread_id: thread.clone(),
            title: Some("Kept".into()),
            pinned: Some(true),
        })
        .await
        .unwrap();
        let local = bound_artifact(&h, LOCAL).await;
        let prod = bound_artifact(&h, PROD).await;
        for artifact in [&local, &prod] {
            let Response::RunArtifact { query_id, .. } = h
                .req(Request::RunArtifact {
                    artifact_id: artifact.id.clone(),
                    sql: artifact.draft_sql.clone(),
                    params: artifact.draft_params.clone(),
                })
                .await
                .unwrap()
            else {
                panic!()
            };
            watch_query(&mut h.rx, Some(&h.session), &query_id, true).await;
        }
        // Before the restart the person still sees what they typed.
        let Response::GetArtifact { artifact } = h
            .req(Request::GetArtifact {
                artifact_id: prod.id.clone(),
            })
            .await
            .unwrap()
        else {
            panic!()
        };
        assert!(artifact.draft_params[0].value.is_some());
        assert!(artifact.versions[0].params[0].value.is_some());
        assert!(artifact.versions[0].result_available);

        let host = h.service.tool_host(h.agent_actor(&thread));
        let call = {
            let host = host.clone();
            tokio::spawn(async move {
                host.call(ToolCall::RunReadQuery {
                    connection_id: PROD.into(),
                    sql: format!("select id, name from events where name <> '{SENTINEL_LITERAL}'"),
                    params: vec![],
                    title: "Agent".into(),
                    note: None,
                })
                .await
            })
        };
        let request = next_access_request(&mut h.rx).await;
        let Response::ResolveAccess { grant: Some(grant) } = h
            .req(Request::ResolveAccess {
                access_request_id: request.id,
                allow: true,
                denied_columns: vec![],
            })
            .await
            .unwrap()
        else {
            panic!()
        };
        call.await.unwrap().unwrap();
        h.service.shutdown().await;
        (local.id, prod.id, thread, grant.id, h.secrets.clone())
    };

    let h = Harness::build_with(Some(path.clone()), |_| {}, false, Some(secrets)).await;
    let Response::GetArtifact { artifact: local } = h
        .req(Request::GetArtifact {
            artifact_id: local_id,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(
        local.draft_params[0].value.is_some(),
        "local values may persist"
    );
    assert!(local.versions[0].params[0].value.is_some());
    assert!(
        !local.versions[0].result_available,
        "rows never survive a restart"
    );
    assert!(local.versions[0].result.is_some(), "the summary does");
    let Response::GetArtifact { artifact: prod } = h
        .req(Request::GetArtifact {
            artifact_id: prod_id.clone(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(prod.draft_params[0].value, None);
    assert_eq!(prod.draft_params[0].label, "min");
    assert_eq!(prod.versions[0].params[0].value, None);
    let missing = h.run(&prod_id, &prod.draft_sql).await.unwrap_err();
    assert_eq!(missing.code, ErrorCode::MissingBinding);

    let Response::GetThread { thread } = h.req(Request::GetThread { thread_id }).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(thread.summary.title, "Kept");
    assert!(thread.summary.pinned);
    assert_eq!(thread.artifact_ids.len(), 1);
    let Response::ListGrants { grants } = h
        .req(Request::ListGrants {
            project_id: PROJECT.into(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    // Grants never outlive the run that made them.
    assert!(
        grants
            .iter()
            .any(|g| g.id == grant_id && g.revoked_at.is_some())
    );
    let page = h
        .req(Request::GetPage {
            result_id: local.versions[0].result.clone().unwrap().result_id,
            sequence: 0,
        })
        .await
        .unwrap_err();
    assert_eq!(page.code, ErrorCode::ResultExpired);

    // Nothing people wrote is readable on disk. The stored records above show the rest: the local
    // value is kept, the production one is not even kept encrypted.
    let mut bytes = Vec::new();
    for entry in std::fs::read_dir(&path).unwrap() {
        let entry = entry.unwrap();
        // The folder of the link holds no more than its socket.
        if entry.file_type().unwrap().is_file() {
            bytes.extend(std::fs::read(entry.path()).unwrap());
        }
    }
    let text = String::from_utf8_lossy(&bytes).to_string();
    assert!(text.contains(PROD), "the check reads the right files");
    assert!(!text.contains(SENTINEL_VALUE));
    assert!(!text.contains("where id > ?"));
    assert!(!text.contains("con_prod-0"), "row values are never stored");
    assert!(!text.contains("con_local-0"), "row values are never stored");
}

#[tokio::test]
async fn audit_events_hold_no_sql_literals_or_bound_values() {
    let mut h = Harness::new().await;
    let artifact = bound_artifact(&h, SANDBOX).await;
    let Response::RunArtifact { query_id, .. } = h
        .req(Request::RunArtifact {
            artifact_id: artifact.id.clone(),
            sql: format!(
                "select id, name from events where name = '{SENTINEL_LITERAL}' and id > ?"
            ),
            params: artifact.draft_params.clone(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    watch_query(&mut h.rx, Some(&h.session), &query_id, true).await;
    let _ = h
        .run(
            &artifact.id,
            &format!("delete from events where name = '{SENTINEL_LITERAL}'"),
        )
        .await
        .unwrap_err();
    let thread = h.thread().await;
    let host = h.service.tool_host(h.agent_actor(&thread));
    let _ = host
        .call(ToolCall::RunReadQuery {
            connection_id: SANDBOX.into(),
            sql: format!("select recovery_code from accounts where id = '{SENTINEL_LITERAL}'"),
            params: vec![],
            title: "x".into(),
            note: None,
        })
        .await;
    let events = audit_until(&h.service, "query").await;
    assert!(events.len() >= 3);
    let dump = format!("{events:?}");
    assert!(!dump.contains("SENTINEL"), "{dump}");
    assert!(!dump.contains("select"), "{dump}");
    let query = events.iter().find(|e| e.kind == "query").unwrap();
    assert_eq!(query.rows, Some(3));
    assert_eq!(query.outcome, "finished");
    assert_eq!(query.actor, Actor::Person);
    assert_eq!(query.connection_id, Some(SANDBOX.into()));
    assert_eq!(query.revision, Some(1));
    assert!(query.request_id.starts_with("req-"));
    assert_eq!(query.authorization, "person");
    let refused = events.iter().filter(|e| e.kind == "refused").count();
    assert!(refused >= 1);
}

async fn storage(h: &Harness) -> ContentStorage {
    let Response::Bootstrap {
        content_storage, ..
    } = h.req(Request::Bootstrap).await.unwrap()
    else {
        panic!()
    };
    content_storage
}

async fn threads(h: &Harness) -> usize {
    let Response::ListThreads { threads } = h
        .req(Request::ListThreads {
            project_id: PROJECT.into(),
            search: None,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    threads.len()
}

#[tokio::test]
async fn without_a_credential_store_work_goes_on_and_is_not_written_down() {
    let h = Harness::new().await;
    assert_eq!(storage(&h).await, ContentStorage::Kept);
    h.thread().await;
    h.secrets.set_unavailable(true);

    let h = h.restart().await;
    assert!(matches!(
        storage(&h).await,
        ContentStorage::SessionOnly { .. }
    ));
    assert_eq!(threads(&h).await, 0);
    h.thread().await;
    bound_artifact(&h, LOCAL).await;
    assert_eq!(threads(&h).await, 1);
    h.secrets.set_unavailable(false);

    let h = h.restart().await;
    assert_eq!(storage(&h).await, ContentStorage::Kept);
    assert_eq!(threads(&h).await, 1, "the one from the first run");
}

#[tokio::test]
async fn a_newer_schema_stops_the_service_with_a_clear_error() {
    let tmp = tempfile::tempdir().unwrap();
    Harness::build(Some(tmp.path().to_path_buf()), |_| {}, false)
        .await
        .service
        .shutdown()
        .await;
    let raw = rusqlite::Connection::open(tmp.path().join("mirno.sqlite3")).unwrap();
    raw.pragma_update(None, "user_version", 9999).unwrap();
    drop(raw);
    let config = ServiceConfig {
        data_dir: tmp.path().to_path_buf(),
        app_version: "test".into(),
        clock: TestClock::new(),
        agent_clock: TestClock::new(),
        projects: vec![],
        connections: vec![],
        providers: vec![],
        confirmation: TestConfirmation::new(false),
        help: std::sync::Arc::new(mirno_core::NoHelpHost),
        setup: mirno_core::SetupConfig::isolated(),
        gateway: std::sync::Arc::new(mirno_core::Gateway::closed("No link in this test.")),
    };
    let error = Service::start(config).await.err().unwrap();
    assert!(error.message.contains("newer Mirno"), "{error:?}");
}

#[tokio::test]
async fn running_one_statement_or_an_old_version_leaves_the_saved_script_alone() {
    let h = Harness::new().await;
    let artifact = h.artifact(LOCAL).await;
    let script = "select id from accounts;\nselect name from accounts;";
    h.req(Request::UpdateDraft {
        artifact_id: artifact.id.clone(),
        title: None,
        sql: script.into(),
        params: vec![],
    })
    .await
    .unwrap();
    h.run(&artifact.id, "select id from accounts")
        .await
        .unwrap();
    let h = h.restart().await;
    let Response::GetArtifact { artifact } = h
        .req(Request::GetArtifact {
            artifact_id: artifact.id,
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert_eq!(artifact.draft_sql, script);
    assert_eq!(artifact.versions[0].sql, "select id from accounts");
}

#[tokio::test]
async fn an_identity_that_could_not_be_saved_blocks_until_it_can() {
    let mut h = Harness::new().await;
    let artifact = h.artifact(LOCAL).await;
    let raw = rusqlite::Connection::open(h.dir.join("mirno.sqlite3")).unwrap();
    raw.busy_timeout(Duration::from_secs(5)).unwrap();
    raw.execute_batch(
        "CREATE TRIGGER full_disk BEFORE UPDATE OF identity_fingerprint ON connections \
         BEGIN SELECT RAISE(ABORT, 'full'); END;",
    )
    .unwrap();
    for _ in 0..2 {
        let mut rx = h.service.open_session().1;
        if let Ok((query, _)) = h.run(&artifact.id, "select id from accounts").await {
            let seen = watch_query(&mut rx, None, &query, false).await;
            assert!(matches!(seen.terminals[..], [QueryEvent::Failed { .. }]));
        }
    }
    assert!(
        h.db(LOCAL).executed().is_empty(),
        "nothing may run before the identity is saved"
    );
    raw.execute_batch("DROP TRIGGER full_disk").unwrap();
    let (query, _) = h
        .run(&artifact.id, "select id from accounts")
        .await
        .unwrap();
    let seen = watch_query(&mut h.rx, Some(&h.session), &query, true).await;
    assert!(matches!(seen.terminals[..], [QueryEvent::Finished { .. }]));
}

/// The person closed a tab and opened it again from its thread.
#[tokio::test]
async fn a_closed_tab_runs_only_once_it_is_open_again_and_then_stays_open() {
    let sql = "select id from events";
    let h = Harness::new().await;
    let id = h.artifact(LOCAL).await.id;
    let close = Request::CloseArtifact {
        artifact_id: id.clone(),
    };
    h.req(close).await.unwrap();
    let refused = h.run(&id, sql).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Conflict);
    assert!(!open_tabs(&h).await.contains(&id));

    let open = Request::OpenArtifact {
        artifact_id: id.clone(),
    };
    let Response::OpenArtifact { artifact } = h.req(open).await.unwrap() else {
        panic!()
    };
    assert_eq!(artifact.id, id);
    h.run(&id, sql).await.unwrap();
    let h = h.restart().await;
    assert!(open_tabs(&h).await.contains(&id));
}

/// The tab is still on the screen, perhaps with SQL the person wrote.
#[tokio::test]
async fn an_open_tab_outlives_the_thread_it_came_from() {
    let h = Harness::new().await;
    let thread = h.thread().await;
    let create = Request::CreateArtifact {
        connection_id: LOCAL.into(),
        thread_id: Some(thread.clone()),
        title: "From a thread".into(),
        sql: "select id from events".into(),
        params: vec![],
    };
    let Response::CreateArtifact { artifact } = h.req(create).await.unwrap() else {
        panic!()
    };
    let delete = Request::DeleteThread { thread_id: thread };
    h.req(delete).await.unwrap();
    h.run(&artifact.id, &artifact.draft_sql).await.unwrap();
    let h = h.restart().await;
    assert!(open_tabs(&h).await.contains(&artifact.id));
}

async fn open_tabs(h: &Harness) -> Vec<ArtifactId> {
    let list = Request::ListArtifacts {
        project_id: PROJECT.into(),
    };
    let Response::ListArtifacts { artifacts } = h.req(list).await.unwrap() else {
        panic!()
    };
    artifacts.into_iter().map(|a| a.id).collect()
}
