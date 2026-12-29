//! Drafts, calls and checks that several areas use.

use crate::common::*;
use mirno_contracts::*;
use std::path::Path;

pub const SENTINEL: &str = "S3ntinel-pw-7f3a91c2";
pub const PASSPHRASE: &str = "S3ntinel-pp-41d8e0b5";
pub const HOST: &str = "db.test";

pub fn server(host: &str, port: u16, user: &str) -> DraftServer {
    DraftServer {
        host: host.into(),
        port,
        database: "app".into(),
        schema: None,
        user: user.into(),
        change_user: None,
        tls: DraftTls::Verify { ca_file: None },
        ssh: None,
    }
}

/// A full path of this system to a file that need not exist. Windows needs a drive in it.
pub fn full_path(rest: &str) -> String {
    let top = if cfg!(windows) { "C:/" } else { "/" };
    format!("{top}{rest}")
}

/// One change to a draft, with what to send for the secrets.
pub type Step = (
    &'static str,
    Box<dyn Fn(&mut ConnectionDraft)>,
    DraftSecrets,
);

pub fn draft(project: &ProjectId, name: &str) -> ConnectionDraft {
    ConnectionDraft {
        connection_id: None,
        project_id: Some(project.clone()),
        base_revision: None,
        name: name.into(),
        environment: Environment::Production,
        endpoint: DraftEndpoint::Postgres {
            server: server(HOST, 5432, "reader"),
        },
        agent_reads: AgentReads::Ask,
        restricted_columns: vec![],
        follows_replaced: false,
    }
}

pub fn keep() -> DraftSecrets {
    DraftSecrets {
        password: SecretChange::Keep,
        change_password: SecretChange::Keep,
        ssh_passphrase: SecretChange::Keep,
    }
}

pub fn password(value: &str) -> DraftSecrets {
    DraftSecrets {
        password: SecretChange::Set {
            value: SecretText::new(value),
        },
        change_password: SecretChange::Keep,
        ssh_passphrase: SecretChange::Keep,
    }
}

pub async fn call(h: &Harness, request: SetupRequest) -> Result<SetupResponse, ServiceError> {
    let envelope = SetupRequestEnvelope {
        protocol: PROTOCOL_VERSION,
        request_id: "setup-1".into(),
        request,
    };
    let answer = h.setup.handle(envelope).await;
    // Every answer must survive the wire format unchanged and carry no secret.
    let text = serde_json::to_string(&answer).unwrap();
    assert!(
        !text.contains(SENTINEL) && !text.contains(PASSPHRASE),
        "{text}"
    );
    match answer.outcome {
        SetupOutcome::Ok { response } => Ok(*response),
        SetupOutcome::Error { error } => Err(error),
    }
}

pub async fn project(h: &Harness, name: &str) -> ProjectId {
    match call(h, SetupRequest::CreateProject { name: name.into() })
        .await
        .unwrap()
    {
        SetupResponse::CreateProject { project } => project.id,
        other => panic!("{other:?}"),
    }
}

pub async fn save(
    h: &Harness,
    draft: ConnectionDraft,
    secrets: DraftSecrets,
) -> Result<(Connection, SecretStates, bool), ServiceError> {
    save_with(h, draft, secrets, None, false).await
}

pub async fn save_with(
    h: &Harness,
    draft: ConnectionDraft,
    secrets: DraftSecrets,
    accept: Option<&str>,
    session_only: bool,
) -> Result<(Connection, SecretStates, bool), ServiceError> {
    match call(
        h,
        SetupRequest::SaveDraft {
            draft,
            secrets,
            accept_database: accept.map(str::to_owned),
            keep_secrets_for_session_only: session_only,
            create_accounts: false,
        },
    )
    .await?
    {
        SetupResponse::SaveDraft {
            connection,
            secrets,
            revision_changed,
            ..
        } => Ok((connection, secrets, revision_changed)),
        other => panic!("{other:?}"),
    }
}

pub async fn check(h: &Harness, draft: ConnectionDraft, secrets: DraftSecrets) -> CheckReport {
    match call(h, SetupRequest::CheckDraft { draft, secrets })
        .await
        .unwrap()
    {
        SetupResponse::CheckDraft { report } => report,
        other => panic!("{other:?}"),
    }
}

pub async fn load(h: &Harness, id: &ConnectionId) -> (ConnectionDraft, SecretStates) {
    match call(
        h,
        SetupRequest::LoadDraft {
            project_id: None,
            connection_id: Some(id.clone()),
        },
    )
    .await
    .unwrap()
    {
        SetupResponse::LoadDraft { draft, secrets, .. } => (draft, secrets),
        other => panic!("{other:?}"),
    }
}

pub async fn connections_of(h: &Harness, project: &ProjectId) -> Vec<Connection> {
    let Response::Bootstrap { connections, .. } = h.req(Request::Bootstrap).await.unwrap() else {
        panic!()
    };
    connections
        .into_iter()
        .filter(|c| c.project_id == *project)
        .collect()
}

pub fn edit(base: &Connection, mut d: ConnectionDraft) -> ConnectionDraft {
    d.connection_id = Some(base.id.clone());
    d.base_revision = Some(base.revision);
    d.project_id = Some(base.project_id.clone());
    d
}

pub fn add_server(h: &Harness, key: &str) -> std::sync::Arc<FakeDb> {
    let db = FakeDb::new(key);
    let tables: Vec<CatalogTable> = db
        .catalog
        .lock()
        .unwrap()
        .iter()
        .cloned()
        .map(|t| CatalogTable {
            has_restricted_columns: false,
            schema: "public".into(),
            ..t
        })
        .collect();
    *db.catalog.lock().unwrap() = tables;
    h.connector.add(key, db.clone());
    db
}

pub fn files_under(dir: &Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_file())
        .collect()
}

pub fn assert_no_secret_on_disk(dir: &Path) {
    for file in files_under(dir) {
        let bytes = std::fs::read(&file).unwrap();
        for needle in [SENTINEL, PASSPHRASE] {
            assert!(
                !bytes.windows(needle.len()).any(|w| w == needle.as_bytes()),
                "secret found in {file:?}"
            );
        }
    }
}

pub fn ssh_draft(p: &ProjectId, pinned: Option<&str>) -> ConnectionDraft {
    let mut d = draft(p, "Tunnel");
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.ssh = Some(DraftSsh {
            host: "jump.test".into(),
            port: 22,
            user: "me".into(),
            host_key: pinned.map(str::to_owned),
            auth: DraftSshAuth::Agent,
        });
    }
    d
}

/// Runs the artifact and returns the code it failed with, if it failed.
pub async fn run_to_end(h: &Harness, artifact: &ArtifactId) -> Option<ErrorCode> {
    let mut rx = h.service.open_session().1;
    let started = h.run(artifact, "select id from accounts").await;
    let (query, _) = match started {
        Ok(started) => started,
        Err(error) => return Some(error.code),
    };
    let seen = watch_query(&mut rx, None, &query, false).await;
    match &seen.terminals[..] {
        [QueryEvent::Failed { error, .. }] => Some(error.code),
        _ => None,
    }
}

pub fn draft_at(p: &ProjectId, name: &str, port: u16) -> ConnectionDraft {
    let mut d = draft(p, name);
    if let DraftEndpoint::Postgres { server } = &mut d.endpoint {
        server.port = port;
    }
    d
}
