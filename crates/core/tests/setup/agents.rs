//! What a person lets agents do on a connection.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;
use std::sync::atomic::Ordering;

const EVENTS: &str = "select id, name from events";

/// A local connection of the person's own, whose agents send what they read off the device.
struct Own {
    h: Harness,
    project: ProjectId,
    connection: Connection,
}

/// Marked Local, and on another computer.
fn local(project: &ProjectId, reads: AgentReads) -> ConnectionDraft {
    let mut d = draft(project, "Shop");
    d.environment = Environment::Local;
    d.agent_reads = reads;
    d
}

async fn own(reads: AgentReads) -> Own {
    let h = Harness::build(None, |_| {}, true).await;
    add_server(&h, "db.test:5432");
    let project = project(&h, "Mine").await;
    let (connection, _, _) = save(&h, local(&project, reads), keep()).await.unwrap();
    Own {
        h,
        project,
        connection,
    }
}

impl Own {
    fn questions(&self) -> usize {
        self.h.confirm.readings.lock().unwrap().len()
    }

    /// What is stored now, ready to be changed and saved.
    async fn stored(&self) -> ConnectionDraft {
        load(&self.h, &self.connection.id).await.0
    }

    async fn thread(&self) -> ThreadId {
        let request = Request::CreateThread {
            project_id: self.project.clone(),
            title: None,
        };
        match self.h.req(request).await.unwrap() {
            Response::CreateThread { thread } => thread.id,
            other => panic!("{other:?}"),
        }
    }

    async fn call(&self, thread: &ThreadId, call: ToolCall) -> Result<ToolOutput, ServiceError> {
        let host = self.h.service.tool_host(self.h.agent_actor(thread));
        host.call(call).await
    }

    async fn read(&self, thread: &ThreadId, sql: &str) -> Result<ToolOutput, ServiceError> {
        self.call(thread, run_call(self.connection.id.as_str(), sql))
            .await
    }
}

#[tokio::test]
async fn one_yes_when_it_is_saved_lets_agents_read_a_database_elsewhere_from_then_on() {
    let own = own(AgentReads::WithoutAsking).await;
    {
        let asked = own.h.confirm.readings.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].connection_name, "Shop");
        assert_eq!(asked[0].project_name, "Mine");
        assert_eq!(asked[0].endpoint_label, "db.test:5432");
    }
    assert_eq!(own.connection.agent_reads, AgentReads::WithoutAsking);
    let thread = own.thread().await;
    own.read(&thread, EVENTS).await.unwrap();
    own.read(&thread, "select id from accounts").await.unwrap();
    // Another conversation is not asked for either, nor one that lasts longer than a grant.
    let other = own.thread().await;
    own.read(&other, EVENTS).await.unwrap();
    own.h
        .clock
        .advance(defaults().grants.default_ttl_seconds + 5);
    own.read(&thread, EVENTS).await.unwrap();
    assert_eq!(own.h.confirm.prompt_count(), 0);
    let audit = own.h.service.audit_events().await.unwrap();
    assert!(
        audit
            .iter()
            .any(|e| e.kind == "grant" && e.authorization == "connection-setting")
    );
}

#[tokio::test]
async fn a_database_on_this_computer_needs_no_second_yes() {
    let h = Harness::build(None, |_| {}, true).await;
    let project = project(&h, "Mine").await;
    // Whoever would answer says no, so a save that works was not asked about.
    h.confirm.allow_changes.store(false, Ordering::SeqCst);
    for (name, host) in [
        ("By name", "localhost"),
        ("By number", "127.0.0.1"),
        ("New number", "[::1]"),
    ] {
        let mut d = local(&project, AgentReads::WithoutAsking);
        d.name = name.into();
        d.endpoint = DraftEndpoint::Postgres {
            server: server(host, 5432, "reader"),
        };
        save(&h, d, keep()).await.unwrap();
    }
    let mut file = local(&project, AgentReads::WithoutAsking);
    file.name = "File".into();
    file.endpoint = DraftEndpoint::Sqlite {
        path: full_path("data/shop.sqlite"),
    };
    save(&h, file, keep()).await.unwrap();
    assert!(h.confirm.readings.lock().unwrap().is_empty());
}

#[tokio::test]
async fn localhost_behind_a_tunnel_is_another_computer() {
    let h = Harness::build(None, |_| {}, true).await;
    let project = project(&h, "Mine").await;
    let mut d = local(&project, AgentReads::WithoutAsking);
    let mut far = server("localhost", 5432, "reader");
    far.ssh = Some(DraftSsh {
        host: "bastion.test".into(),
        port: 22,
        user: "deploy".into(),
        host_key: Some(format!("SHA256:{}", "a".repeat(43))),
        auth: DraftSshAuth::Agent,
    });
    d.endpoint = DraftEndpoint::Postgres { server: far };
    save(&h, d, keep()).await.unwrap();
    assert_eq!(h.confirm.readings.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn the_yes_is_asked_for_again_when_the_connection_loses_its_encryption() {
    let h = Harness::build(None, |_| {}, true).await;
    add_server(&h, "db.test:5432");
    let project = project(&h, "Mine").await;
    let mut d = local(&project, AgentReads::WithoutAsking);
    d.endpoint = DraftEndpoint::Postgres {
        server: server("db.test", 5432, "reader"),
    };
    let (saved, _, _) = save(&h, d, keep()).await.unwrap();
    assert_eq!(h.confirm.readings.lock().unwrap().len(), 1);
    let (mut d, _) = load(&h, &saved.id).await;
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.tls = DraftTls::Unencrypted;
    }
    let (after, _, _) = save(&h, d, keep()).await.unwrap();
    assert!(after.revision > saved.revision);
    {
        let asked = h.confirm.readings.lock().unwrap();
        assert_eq!(asked.len(), 2);
        assert_eq!(asked[1].endpoint_label, "db.test:5432 (unencrypted)");
    }
    // Once it was agreed to, another name needs no question.
    let (mut d, _) = load(&h, &saved.id).await;
    d.name = "Store".into();
    save(&h, d, keep()).await.unwrap();
    assert_eq!(h.confirm.readings.lock().unwrap().len(), 2);
}

#[tokio::test]
async fn without_the_yes_nothing_is_saved() {
    let h = Harness::build(None, |_| {}, true).await;
    add_server(&h, "db.test:5432");
    let project = project(&h, "Mine").await;
    h.confirm.allow_changes.store(false, Ordering::SeqCst);
    let error = save(&h, local(&project, AgentReads::WithoutAsking), keep())
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(connections_of(&h, &project).await.is_empty());
}

#[tokio::test]
async fn only_a_local_connection_can_be_read_without_asking() {
    let own = own(AgentReads::WithoutAsking).await;
    for environment in [
        Environment::Sandbox,
        Environment::ProductionDump,
        Environment::Production,
        Environment::Unclassified,
    ] {
        let mut new = local(&own.project, AgentReads::WithoutAsking);
        new.name = "Another".into();
        new.environment = environment;
        let mut changed = own.stored().await;
        changed.environment = environment;
        for d in [new, changed] {
            let error = save(&own.h, d, keep()).await.unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest, "{environment:?}");
        }
    }
    assert_eq!(own.questions(), 1);
}

#[tokio::test]
async fn the_yes_is_asked_for_again_when_agents_would_read_something_else() {
    let own = own(AgentReads::WithoutAsking).await;
    let hide = |d: &mut ConnectionDraft, columns: &[&str]| {
        d.restricted_columns = columns
            .iter()
            .map(|column| RestrictedColumn {
                table: "accounts".into(),
                column: (*column).into(),
            })
            .collect();
    };
    // Another name or more hidden columns let nobody read more.
    let mut d = own.stored().await;
    d.name = "Store".into();
    save(&own.h, d, keep()).await.unwrap();
    let mut d = own.stored().await;
    hide(&mut d, &["recovery_code", "email"]);
    save(&own.h, d, keep()).await.unwrap();
    assert_eq!(own.questions(), 1);

    let mut d = own.stored().await;
    hide(&mut d, &["Recovery_Code"]);
    save(&own.h, d, keep()).await.unwrap();
    assert_eq!(own.questions(), 2);
    assert_eq!(
        own.h.confirm.readings.lock().unwrap()[1].hidden_columns,
        ["accounts.Recovery_Code"]
    );

    let mut d = own.stored().await;
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.database = "other".into();
    }
    save(&own.h, d, keep()).await.unwrap();
    assert_eq!(own.questions(), 3);

    // Another database at the same address, which the person accepts.
    let thread = own.thread().await;
    own.read(&thread, EVENTS).await.unwrap();
    let d = own.stored().await;
    save_with(&own.h, d, keep(), Some("another"), false)
        .await
        .unwrap();
    assert_eq!(own.questions(), 4);
}

#[tokio::test]
async fn hidden_columns_stay_hidden_when_nobody_is_asked() {
    let own = own(AgentReads::WithoutAsking).await;
    let mut d = own.stored().await;
    d.restricted_columns = vec![RestrictedColumn {
        table: "accounts".into(),
        column: "recovery_code".into(),
    }];
    save(&own.h, d, keep()).await.unwrap();
    let thread = own.thread().await;
    for sql in [
        "select recovery_code from accounts",
        "select * from accounts",
    ] {
        assert!(own.read(&thread, sql).await.is_err(), "{sql}");
    }
    own.read(&thread, "select id from accounts").await.unwrap();
}

#[tokio::test]
async fn asking_again_ends_what_agents_could_read() {
    let mut own = own(AgentReads::WithoutAsking).await;
    let thread = own.thread().await;
    own.read(&thread, EVENTS).await.unwrap();
    let mut d = own.stored().await;
    d.agent_reads = AgentReads::Ask;
    let (after, _, changed) = save(&own.h, d, keep()).await.unwrap();
    assert!(changed);
    assert_eq!(after.revision, own.connection.revision + 1);
    let host = own.h.service.tool_host(own.h.agent_actor(&thread));
    let call = spawn_call(&host, run_call(own.connection.id.as_str(), EVENTS));
    let request = next_access_request(&mut own.h.rx).await;
    resolve(&own.h, &request, false).await.unwrap();
    assert!(call.await.unwrap().is_err());
}

#[tokio::test]
async fn a_connection_closed_to_agents_is_refused_without_a_question() {
    let own = own(AgentReads::Never).await;
    assert_eq!(own.questions(), 0, "closing it needs no yes");
    let thread = own.thread().await;
    let connection_id = own.connection.id.clone();
    let calls = [
        run_call(connection_id.as_str(), EVENTS),
        ToolCall::SearchSchema {
            connection_id: connection_id.clone(),
            query: String::new(),
        },
        ToolCall::ProposeChange {
            connection_id: connection_id.clone(),
            title: "T".into(),
            intent: "I".into(),
            sql: "update events set name = 'x' where id = 1".into(),
        },
    ];
    for call in calls {
        let name = call.name();
        let error = own.call(&thread, call).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::PermissionDenied, "{name}");
        assert!(
            error.message.contains("Agents cannot use Shop"),
            "{}",
            error.message
        );
    }
    let targets = own.call(&thread, ToolCall::ListTargets {}).await.unwrap();
    assert!(!targets.text.contains("Shop"), "{}", targets.text);
    assert_eq!(own.h.confirm.prompt_count(), 0);

    // An agent is not even started for it.
    let error = own
        .h
        .req(Request::SendPrompt {
            thread_id: thread,
            connection_id,
            provider_id: PROVIDER.into(),
            text: "How many events?".into(),
            model: None,
            effort: None,
            summary: None,
            attachments: vec![],
            about: None,
        })
        .await
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
}

#[tokio::test]
async fn the_choice_survives_a_restart() {
    for reads in [AgentReads::WithoutAsking, AgentReads::Never] {
        let own = own(reads).await;
        let id = own.connection.id.clone();
        let h = own.h.restart().await;
        assert_eq!(load(&h, &id).await.0.agent_reads, reads);
        assert_eq!(connections_of(&h, &own.project).await[0].revision, 1);
    }
}

#[tokio::test]
async fn a_check_lists_the_columns_and_marks_the_ones_that_read_like_secrets() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    let project = project(&h, "Mine").await;
    let twin = {
        let mut catalog = db.catalog.lock().unwrap();
        let mut twin = catalog
            .iter()
            .find(|table| table.name == "accounts")
            .unwrap()
            .clone();
        twin.schema = "archive".into();
        twin.name = "Accounts".into();
        twin.columns = ["id", "apiKey", "PasswordHash", "tokens", "secretary"]
            .map(|name| column(name, "text"))
            .into();
        catalog.push(twin.clone());
        twin
    };
    let report = check(&h, draft(&project, "A"), keep()).await;
    let tables = report.tables.unwrap();
    // A column is hidden by the name of its table, in every schema.
    let accounts: Vec<&FoundTable> = tables
        .iter()
        .filter(|table| table.name.eq_ignore_ascii_case(&twin.name))
        .collect();
    assert_eq!(accounts.len(), 1);
    let sensitive: Vec<&str> = accounts[0]
        .columns
        .iter()
        .filter(|column| column.looks_sensitive)
        .map(|column| column.name.as_str())
        .collect();
    assert_eq!(
        sensitive,
        ["recovery_code", "apiKey", "PasswordHash", "tokens"]
    );
    let ids = accounts[0].columns.iter().filter(|c| c.name == "id");
    assert_eq!(ids.count(), 1);
}

#[tokio::test]
async fn a_check_that_read_no_definitions_lists_no_columns() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    let project = project(&h, "Mine").await;
    *db.catalog_failure.lock().unwrap() = Some(mirno_drivers::DriverError::new(
        ErrorCode::ConnectionFailed,
        "Not allowed.",
    ));
    let report = check(&h, draft(&project, "A"), keep()).await;
    assert_eq!(report.outcome, CheckOutcome::Connected);
    assert_eq!(report.tables, None);
}
