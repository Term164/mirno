//! A host starts with the samples, and starts without them.

#![allow(clippy::unwrap_used, reason = "tests")]

use async_trait::async_trait;
use mirno_contracts::{
    Connection, Outcome, PROTOCOL_VERSION, Project, Request, RequestEnvelope, Response,
};
use mirno_core::{
    MemorySecrets, NoFileDialogs, NoWindows, Question, Service, ServiceConfig, SetupConfig,
    TrustedConfirmation,
};
use mirno_samples::{SampleError, Samples};
use std::{path::Path, sync::Arc};

struct NeverConfirm;

#[async_trait]
impl TrustedConfirmation for NeverConfirm {
    async fn confirm(&self, _question: Question) -> bool {
        false
    }
}

fn empty(data_dir: &Path, secrets: &Arc<MemorySecrets>) -> ServiceConfig {
    let setup = SetupConfig::new(
        secrets.clone(),
        Arc::new(NoWindows),
        Arc::new(NoFileDialogs),
    );
    ServiceConfig::new(data_dir, "test", Arc::new(NeverConfirm), setup)
}

async fn contents(config: ServiceConfig) -> (Vec<Project>, Vec<Connection>, usize) {
    let service = Service::start(config).await.unwrap();
    let (session, _events) = service.open_session();
    let envelope = RequestEnvelope {
        protocol: PROTOCOL_VERSION,
        request_id: "start".into(),
        request: Request::Bootstrap,
    };
    let Outcome::Ok { response } = session.handle(envelope).await.outcome else {
        panic!("the service did not answer");
    };
    let Response::Bootstrap {
        projects,
        connections,
        providers,
        ..
    } = *response
    else {
        panic!("another answer");
    };
    service.shutdown().await;
    (projects, connections, providers.len())
}

#[tokio::test]
async fn an_app_without_samples_starts_empty_even_where_samples_were_used_before() {
    let dir = tempfile::tempdir().unwrap();
    let secrets = Arc::new(MemorySecrets::new());

    let (projects, connections, providers) = contents(empty(dir.path(), &secrets)).await;
    assert!(projects.is_empty() && connections.is_empty());
    assert_eq!(providers, 0);

    let mut config = empty(dir.path(), &secrets);
    Samples::in_files(dir.path()).unwrap().add_to(&mut config);
    let (projects, connections, providers) = contents(config).await;
    assert!(!projects.is_empty() && projects.iter().all(|p| p.sample_data));
    assert!(!connections.is_empty());
    assert_eq!(providers, 1);

    let (projects, connections, _) = contents(empty(dir.path(), &secrets)).await;
    assert!(projects.is_empty() && connections.is_empty());
}

#[test]
fn samples_that_cannot_be_written_are_an_error() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(mirno_samples::folder(dir.path()), "not a folder").unwrap();
    assert!(matches!(
        Samples::in_files(dir.path()),
        Err(SampleError::Write(_))
    ));
}
