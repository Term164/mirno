#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]
//! Runs in its own process so one global subscriber can record every log line at the most
//! detailed level while secrets flow through setup, failing checks and restarts.
mod common;
use common::*;
use mirno_contracts::*;
use std::sync::{Arc, Mutex};
use tracing_subscriber::fmt::MakeWriter;

const SENTINEL: &str = "S3ntinel-log-5d1c77aa";

#[derive(Clone, Default)]
struct Capture(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Capture {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> MakeWriter<'a> for Capture {
    type Writer = Capture;
    fn make_writer(&'a self) -> Self::Writer {
        self.clone()
    }
}

async fn call(h: &Harness, request: SetupRequest) -> Result<SetupResponse, ServiceError> {
    let answer = h
        .setup
        .handle(SetupRequestEnvelope {
            protocol: PROTOCOL_VERSION,
            request_id: "log".into(),
            request,
        })
        .await;
    match answer.outcome {
        SetupOutcome::Ok { response } => Ok(*response),
        SetupOutcome::Error { error } => Err(error),
    }
}

#[tokio::test]
async fn no_log_line_holds_a_secret() {
    let capture = Capture::default();
    tracing::subscriber::set_global_default(
        tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_writer(capture.clone())
            .finish(),
    )
    .unwrap();
    let h = Harness::new().await;
    let db = FakeDb::new("db.test:5432");
    h.connector.add("db.test:5432", db);
    let SetupResponse::CreateProject { project } = call(
        &h,
        SetupRequest::CreateProject {
            name: "Mine".into(),
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    let draft = ConnectionDraft {
        connection_id: None,
        project_id: Some(project.id.clone()),
        base_revision: None,
        name: "A".into(),
        environment: Environment::Production,
        endpoint: DraftEndpoint::Postgres {
            server: DraftServer {
                host: "db.test".into(),
                port: 5432,
                database: "app".into(),
                schema: None,
                user: "reader".into(),
                change_user: None,
                tls: DraftTls::Verify { ca_file: None },
                ssh: None,
            },
        },
        agent_reads: AgentReads::Ask,
        restricted_columns: vec![],
        follows_replaced: false,
    };
    let secrets = DraftSecrets {
        password: SecretChange::Set {
            value: SecretText::new(SENTINEL),
        },
        change_password: SecretChange::Keep,
        ssh_passphrase: SecretChange::Keep,
    };
    // Check, a failing check, save, a refused save with the store down, and a restart.
    call(
        &h,
        SetupRequest::CheckDraft {
            draft: draft.clone(),
            secrets: secrets.clone(),
        },
    )
    .await
    .unwrap();
    h.connector.failures.lock().unwrap().insert(
        "db.test:5432".into(),
        mirno_drivers::DriverError::new(
            ErrorCode::ConnectionFailed,
            "Password authentication failed.",
        ),
    );
    call(
        &h,
        SetupRequest::CheckDraft {
            draft: draft.clone(),
            secrets: secrets.clone(),
        },
    )
    .await
    .unwrap();
    h.connector.failures.lock().unwrap().clear();
    h.secrets.set_unavailable(true);
    let _ = call(
        &h,
        SetupRequest::SaveDraft {
            draft: draft.clone(),
            secrets: secrets.clone(),
            accept_database: None,
            keep_secrets_for_session_only: false,
            create_accounts: false,
        },
    )
    .await;
    h.secrets.set_unavailable(false);
    call(
        &h,
        SetupRequest::SaveDraft {
            draft,
            secrets,
            accept_database: None,
            keep_secrets_for_session_only: false,
            create_accounts: false,
        },
    )
    .await
    .unwrap();
    let h = h.restart().await;
    drop(h);
    let logged = String::from_utf8_lossy(&capture.0.lock().unwrap()).into_owned();
    assert!(!logged.is_empty());
    assert!(!logged.contains(SENTINEL));
}
