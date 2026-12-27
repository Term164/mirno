#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]
mod common;
use common::TestConfirmation;
use mirno_agents::simulator::{SIMULATOR_ID, Simulator};
use mirno_contracts::*;
use mirno_core::{ConnectionSeed, FixedClock, Service, ServiceConfig, ServiceOptions};
use mirno_drivers::{Credentials, DriverError, Endpoint};
use mirno_fixtures as fixtures;
use std::sync::Arc;

async fn start(
    dir: &std::path::Path,
    data: &std::path::Path,
) -> (Arc<Service>, Arc<TestConfirmation>) {
    start_with(dir, data, ServiceOptions::standard()).await
}

async fn start_with(
    dir: &std::path::Path,
    data: &std::path::Path,
    options: ServiceOptions,
) -> (Arc<Service>, Arc<TestConfirmation>) {
    fixtures::build_sqlite(dir).unwrap();
    let seeds: Vec<ConnectionSeed> = fixtures::connections()
        .into_iter()
        .map(|c| ConnectionSeed {
            connection_id: c.id.clone(),
            project_id: c.project_id.clone(),
            name: c.name.clone(),
            environment: c.environment,
            dialect: c.dialect,
            endpoint: Endpoint::Sqlite {
                path: fixtures::path_for(dir, &c),
            },
            credentials: Credentials::default(),
            change_login: None,
            endpoint_label: c.file_name.clone(),
            database: c.database.clone(),
            schema: c.schema.clone(),
            snapshot_at: c.snapshot_at.clone(),
            restricted_columns: c.restricted_columns.clone(),
            agent_reads: AgentReads::Ask,
        })
        .collect();
    let confirm = TestConfirmation::new(true);
    let config = ServiceConfig {
        data_dir: data.to_path_buf(),
        app_version: "test".into(),
        clock: Arc::new(mirno_core::SystemClock),
        agent_clock: Arc::new(FixedClock(fixtures::clock_now())),
        projects: fixtures::projects(),
        connections: seeds,
        providers: vec![Arc::new(Simulator::default())],
        confirmation: confirm.clone(),
        help: Arc::new(mirno_core::NoHelpHost),
        setup: mirno_core::SetupConfig::isolated(),
        gateway: Arc::new(mirno_core::Gateway::closed("No link in this test.")),
    };
    (Service::start_with(config, options).await.unwrap(), confirm)
}

async fn req(
    session: &mirno_core::ClientSession,
    request: Request,
) -> Result<Response, ServiceError> {
    let envelope = RequestEnvelope {
        protocol: PROTOCOL_VERSION,
        request_id: "e2e".into(),
        request,
    };
    match session.handle(envelope).await.outcome {
        Outcome::Ok { response } => Ok(*response),
        Outcome::Error { error } => Err(error),
    }
}

#[tokio::test]
async fn the_signup_question_on_production_end_to_end() {
    let fixtures_dir = tempfile::tempdir().unwrap();
    let data_dir = tempfile::tempdir().unwrap();
    let (service, confirm) = start(fixtures_dir.path(), data_dir.path()).await;
    let (session, mut rx) = service.open_session();

    let Response::CreateThread { thread } = req(
        &session,
        Request::CreateThread {
            project_id: fixtures::PROJECT_LUMEN.into(),
            title: None,
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    let prompt = Simulator::example_prompts()
        .iter()
        .find(|p| p.to_lowercase().contains("signup"))
        .expect("a signup example prompt")
        .clone();
    req(
        &session,
        Request::SendPrompt {
            thread_id: thread.id.clone(),
            connection_id: "con_lumen_production".into(),
            provider_id: SIMULATOR_ID.into(),
            model: None,
            effort: None,
            text: prompt,
            summary: None,
            attachments: vec![],
            about: None,
        },
    )
    .await
    .unwrap();

    let mut asked = 0;
    let outcome = loop {
        let event = tokio::time::timeout(std::time::Duration::from_secs(30), rx.recv())
            .await
            .expect("timed out")
            .expect("closed");
        match event {
            ServiceEvent::Agent {
                event: AgentEvent::AccessRequested { request, .. },
            } => {
                asked += 1;
                assert_eq!(
                    request.target.connection_id,
                    ConnectionId::from("con_lumen_production")
                );
                assert!(!request.actions.contains(&GrantAction::ShareWithProvider));
                let Response::ResolveAccess { grant } = req(
                    &session,
                    Request::ResolveAccess {
                        access_request_id: request.id,
                        allow: true,
                        denied_columns: vec![],
                    },
                )
                .await
                .unwrap() else {
                    panic!()
                };
                assert!(grant.is_some());
            }
            ServiceEvent::Agent {
                event: AgentEvent::TurnFinished { outcome, error, .. },
            } => break (outcome, error),
            _ => {}
        }
    };
    if outcome.0 != TurnOutcome::Completed {
        let Response::GetThread { thread } = req(
            &session,
            Request::GetThread {
                thread_id: thread.id.clone(),
            },
        )
        .await
        .unwrap() else {
            panic!()
        };
        panic!("{:?}", thread.messages);
    }
    assert_eq!(asked, 1, "one question covers the definition and the read");
    assert_eq!(confirm.prompt_count(), asked);

    let Response::GetThread { thread } = req(
        &session,
        Request::GetThread {
            thread_id: thread.id,
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    let agent = thread
        .messages
        .iter()
        .find(|m| m.role == MessageRole::Agent)
        .unwrap();
    let text: String = agent
        .parts
        .iter()
        .filter_map(|p| match p {
            MessagePart::Text { text } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert!(text.contains("Slovenia"), "{text}");
    assert!(text.contains("19"), "{text}");
    assert!(!text.contains("SENTINEL"));
    assert_eq!(thread.artifact_ids.len(), 1);
    let Response::GetArtifact { artifact } = req(
        &session,
        Request::GetArtifact {
            artifact_id: thread.artifact_ids[0].clone(),
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    assert_eq!(
        artifact.target.connection_id,
        ConnectionId::from("con_lumen_production")
    );
    assert!(artifact.versions[0].note.is_some());
    assert!(artifact.versions[0].result.is_some());
    let audit = service.audit_events().await.unwrap();
    assert!(
        audit
            .iter()
            .any(|e| e.kind == "query" && e.outcome == "finished")
    );
    assert!(!format!("{audit:?}").contains("SENTINEL"));
    service.shutdown().await;
}

#[tokio::test]
async fn a_person_runs_a_real_query_and_agents_cannot_read_restricted_codes() {
    let fixtures_dir = tempfile::tempdir().unwrap();
    let data_dir = tempfile::tempdir().unwrap();
    let (service, _) = start(fixtures_dir.path(), data_dir.path()).await;
    let (session, mut rx) = service.open_session();
    let Response::CreateArtifact { artifact } = req(
        &session,
        Request::CreateArtifact {
            connection_id: "con_lumen_local".into(),
            thread_id: None,
            title: "Accounts".into(),
            sql: "select count(*) from accounts".into(),
            params: vec![],
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    let Response::RunArtifact { query_id, .. } = req(
        &session,
        Request::RunArtifact {
            artifact_id: artifact.id,
            sql: "select id, recovery_code from accounts limit 3".into(),
            params: vec![],
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    let seen = common::watch_query(&mut rx, Some(&session), &query_id, true).await;
    let Some(QueryEvent::Finished { summary, .. }) = seen.terminals.first() else {
        panic!("{seen:?}")
    };
    assert_eq!(summary.rows, 3);

    let thread = match req(
        &session,
        Request::CreateThread {
            project_id: fixtures::PROJECT_LUMEN.into(),
            title: None,
        },
    )
    .await
    .unwrap()
    {
        Response::CreateThread { thread } => thread.id,
        _ => panic!(),
    };
    let host = service.tool_host(Actor::Agent {
        provider_id: SIMULATOR_ID.into(),
        thread_id: thread,
    });
    let error = host
        .call(ToolCall::RunReadQuery {
            connection_id: "con_lumen_local".into(),
            sql: "select * from accounts".into(),
            params: vec![],
            title: "x".into(),
            note: None,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(error.message.contains("recovery_code"));
    let ok = host
        .call(ToolCall::RunReadQuery {
            connection_id: "con_lumen_local".into(),
            sql: "select count(*) from accounts".into(),
            params: vec![],
            title: "x".into(),
            note: None,
        })
        .await
        .unwrap();
    assert!(!ok.text.contains("SENTINEL"));
    service.shutdown().await;
}

/// Records the scope the service hands to the engine, then delegates to the real driver.
struct Spy {
    scopes: Arc<std::sync::Mutex<Vec<mirno_drivers::ReadScope>>>,
}

struct SpySession {
    inner: Box<dyn mirno_drivers::Session>,
    scopes: Arc<std::sync::Mutex<Vec<mirno_drivers::ReadScope>>>,
}

#[async_trait::async_trait]
impl mirno_core::Connector for Spy {
    async fn connect(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        role: mirno_drivers::SessionRole,
    ) -> Result<Box<dyn mirno_drivers::Session>, mirno_drivers::DriverError> {
        Ok(Box::new(SpySession {
            inner: mirno_drivers::connect(endpoint, credentials, role).await?,
            scopes: Arc::clone(&self.scopes),
        }))
    }

    async fn open_writer(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        expected: &mirno_drivers::ServerIdentity,
        rights: mirno_drivers::WriteRights,
        set: mirno_drivers::ChangeSet,
        limits: mirno_drivers::WriteLimits,
    ) -> Result<Box<dyn mirno_drivers::ChangeWriter>, mirno_drivers::DriverError> {
        mirno_core::DriverConnector
            .open_writer(endpoint, credentials, expected, rights, set, limits)
            .await
    }

    async fn check_writer(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        expected: &mirno_drivers::ServerIdentity,
        rights: mirno_drivers::WriteRights,
    ) -> Result<(), mirno_drivers::DriverError> {
        mirno_core::DriverConnector
            .check_writer(endpoint, credentials, expected, rights)
            .await
    }

    async fn run_account_statements(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        expected: &mirno_drivers::ServerIdentity,
        statements: &mirno_drivers::AccountStatements,
    ) -> Result<(), DriverError> {
        mirno_core::DriverConnector
            .run_account_statements(endpoint, credentials, expected, statements)
            .await
    }

    async fn finish_interrupted_write(
        &self,
        endpoint: &Endpoint,
    ) -> Result<(), mirno_drivers::DriverError> {
        mirno_drivers::finish_interrupted_write(endpoint).await
    }
}

#[async_trait::async_trait]
impl mirno_drivers::Session for SpySession {
    fn identity(&self) -> &mirno_drivers::ServerIdentity {
        self.inner.identity()
    }
    fn capabilities(&self) -> Capabilities {
        self.inner.capabilities()
    }
    fn cancel_handle(&self) -> Arc<dyn mirno_drivers::CancelHandle> {
        self.inner.cancel_handle()
    }
    async fn verify_identity(&mut self) -> Result<(), mirno_drivers::DriverError> {
        self.inner.verify_identity().await
    }
    async fn query(
        &mut self,
        query: mirno_drivers::ReadQuery,
        sink: tokio::sync::mpsc::Sender<mirno_drivers::DriverEvent>,
    ) -> Result<mirno_drivers::QueryStats, mirno_drivers::DriverError> {
        self.scopes.lock().unwrap().push(query.scope.clone());
        self.inner.query(query, sink).await
    }
    async fn catalog(
        &mut self,
        timeout: std::time::Duration,
    ) -> Result<Vec<CatalogTable>, mirno_drivers::DriverError> {
        self.inner.catalog(timeout).await
    }
    async fn objects(
        &mut self,
        timeout: std::time::Duration,
    ) -> Result<mirno_contracts::DatabaseObjects, mirno_drivers::DriverError> {
        self.inner.objects(timeout).await
    }
    async fn definition(
        &mut self,
        object: mirno_contracts::DefinedObject,
        timeout: std::time::Duration,
    ) -> Result<Option<String>, mirno_drivers::DriverError> {
        self.inner.definition(object, timeout).await
    }
    async fn explain(
        &mut self,
        request: mirno_drivers::ExplainRequest,
    ) -> Result<mirno_drivers::Plan, mirno_drivers::DriverError> {
        self.inner.explain(request).await
    }
    async fn resolve_change(
        &mut self,
        request: mirno_drivers::ChangeRequest,
    ) -> Result<mirno_drivers::Resolved, mirno_drivers::DriverError> {
        self.scopes.lock().unwrap().push(request.scope.clone());
        self.inner.resolve_change(request).await
    }
    async fn compare_change(
        &mut self,
        set: mirno_drivers::ChangeSet,
        value_max_bytes: usize,
        timeout: std::time::Duration,
    ) -> Result<mirno_drivers::Compared, mirno_drivers::DriverError> {
        self.inner
            .compare_change(set, value_max_bytes, timeout)
            .await
    }
}

#[tokio::test]
async fn the_engine_alone_refuses_a_restricted_column_with_the_scope_core_builds() {
    let fixtures_dir = tempfile::tempdir().unwrap();
    let data_dir = tempfile::tempdir().unwrap();
    let scopes = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut options = ServiceOptions::standard();
    options.connector = Arc::new(Spy {
        scopes: Arc::clone(&scopes),
    });
    let (service, _) = start_with(fixtures_dir.path(), data_dir.path(), options).await;
    let (session, _rx) = service.open_session();
    let Response::CreateThread { thread } = req(
        &session,
        Request::CreateThread {
            project_id: fixtures::PROJECT_LUMEN.into(),
            title: None,
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    let host = service.tool_host(Actor::Agent {
        provider_id: SIMULATOR_ID.into(),
        thread_id: thread.id,
    });
    host.call(ToolCall::RunReadQuery {
        connection_id: "con_lumen_local".into(),
        sql: "select count(*) from accounts".into(),
        params: vec![],
        title: "x".into(),
        note: None,
    })
    .await
    .unwrap();
    let scope = scopes.lock().unwrap().last().cloned().unwrap();
    assert!(
        scope
            .denied_columns
            .iter()
            .any(|d| d.column == "recovery_code"
                && d.table.as_ref().is_some_and(|t| t.name == "accounts")),
        "{scope:?}"
    );

    // Skip every check in core: talk to the real driver with that scope.
    let connection = fixtures::connections()
        .into_iter()
        .find(|c| c.id == ConnectionId::from("con_lumen_local"))
        .unwrap();
    let mut direct = mirno_drivers::connect(
        &Endpoint::Sqlite {
            path: fixtures::path_for(fixtures_dir.path(), &connection),
        },
        &Credentials::default(),
        mirno_drivers::SessionRole::AgentReader,
    )
    .await
    .unwrap();
    for sql in [
        "select recovery_code from accounts",
        "select * from accounts",
        "select a.id from accounts a natural join accounts b",
        "select id from accounts where recovery_code is not null",
    ] {
        let (sink, _rx) = tokio::sync::mpsc::channel(8);
        let error = direct
            .query(
                mirno_drivers::ReadQuery {
                    sql: sql.into(),
                    params: vec![],
                    timeout: std::time::Duration::from_secs(5),
                    max_rows: 10,
                    max_bytes: 100_000,
                    batch_rows: 10,
                    batch_bytes: 100_000,
                    cell_preview_bytes: 100,
                    long_values: mirno_drivers::LongValues::default(),
                    scope: scope.clone(),
                    names: Some(mirno_drivers::StatementNames::default()),
                },
                sink,
            )
            .await
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::PermissionDenied, "{sql}: {error:?}");
    }
    service.shutdown().await;
}
