//! A service with fakes around it, for tests that go through its real requests.

#![allow(
    dead_code,
    unused_imports,
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "each test binary uses a part of this"
)]

mod bench;
mod calls;
mod db;
mod events;
mod files;
mod people;

pub use bench::*;
pub use calls::*;
pub use db::*;
pub use events::*;
pub use files::*;
pub use people::*;

use mirno_agents::{ProgramChoice, Prompt, ProviderEvent, ToolHost};
use mirno_contracts::{
    Actor, AgentReads, ConnectionId, Dialect, Environment, Outcome, PROTOCOL_VERSION, Project,
    Request, RequestEnvelope, Response, ReviewOutcome, ReviewRequest, ReviewRequestEnvelope,
    ReviewResponse, ServiceError, ServiceEvent, ThreadId, TurnOutcome,
};
use mirno_core::{
    ClientSession, ConnectionSeed, Connector, Gateway, MemorySecrets, Service, ServiceConfig,
    ServiceOptions, SetupConfig, SetupSession,
};
use mirno_drivers::{Credentials, Endpoint};
use std::{
    collections::HashMap,
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
};
use tokio::sync::{mpsc, watch};

pub const PROJECT: &str = "prj_test";
pub const LOCAL: &str = "con_local";
pub const SANDBOX: &str = "con_sandbox";
pub const PROD: &str = "con_prod";
pub const OTHER_PROJECT: &str = "prj_other";
pub const OTHER: &str = "con_other";
pub const PROVIDER: &str = "script";
/// Runs the same script as the first one.
pub const OTHER_PROVIDER: &str = "other-script";

pub struct Harness {
    pub service: Arc<Service>,
    pub session: ClientSession,
    pub rx: mpsc::Receiver<ServiceEvent>,
    pub clock: Arc<TestClock>,
    pub confirm: Arc<TestConfirmation>,
    pub provider: Arc<ScriptProvider>,
    pub dbs: HashMap<String, Arc<FakeDb>>,
    pub dir: PathBuf,
    pub _tmp: Option<tempfile::TempDir>,
    pub options: ServiceOptions,
    pub connector: Arc<FakeConnector>,
    pub secrets: Arc<MemorySecrets>,
    pub setup_host: Arc<TestSetupHost>,
    pub probe: Arc<TestProbe>,
    pub setup: SetupSession,
    pub help: Arc<TestHelpHost>,
}

pub fn seed(id: &str, env: Environment, restricted: bool) -> ConnectionSeed {
    ConnectionSeed {
        connection_id: ConnectionId::from(id),
        project_id: PROJECT.into(),
        name: id.into(),
        environment: env,
        dialect: Dialect::Sqlite,
        endpoint: Endpoint::Sqlite {
            path: PathBuf::from(id),
        },
        credentials: Credentials::default(),
        change_login: None,
        endpoint_label: format!("{id}.db"),
        database: "main".into(),
        schema: None,
        snapshot_at: None,
        restricted_columns: if restricted {
            vec![("accounts".into(), "recovery_code".into())]
        } else {
            vec![]
        },
        agent_reads: AgentReads::Ask,
    }
}

pub fn fast_options(connector: Arc<dyn Connector>) -> ServiceOptions {
    let mut options = ServiceOptions::standard();
    options.connector = connector;
    options.limits.metadata.timeout_ms = 300;
    options.limits.manual.timeout_ms = 2000;
    options.limits.agent.timeout_ms = 2000;
    options.limits.batch.acknowledge_timeout_ms = 300;
    options.grants.access_request_timeout_seconds = 5;
    options
}

pub fn script(
    f: impl Fn(
        Prompt,
        Arc<dyn ToolHost>,
        mpsc::Sender<ProviderEvent>,
        watch::Receiver<bool>,
    ) -> Pin<Box<dyn Future<Output = Result<TurnOutcome, ServiceError>> + Send>>
    + Send
    + Sync
    + 'static,
) -> Script {
    Arc::new(f)
}

pub fn idle_script() -> Script {
    script(|_, _, _, _| Box::pin(async { Ok(TurnOutcome::Completed) }))
}

impl Harness {
    pub async fn new() -> Self {
        Self::build(None, |_| {}, false).await
    }

    pub async fn build(
        dir: Option<PathBuf>,
        tune: impl FnOnce(&mut ServiceOptions),
        agent_leaves_device: bool,
    ) -> Self {
        Self::build_with(dir, tune, agent_leaves_device, None).await
    }

    /// Stops the service and starts a new one on the same data directory and credential store.
    pub async fn restart(self) -> Self {
        self.restart_with(|_| {}).await
    }

    pub async fn restart_with(mut self, tune: impl FnOnce(&mut ServiceOptions)) -> Self {
        let tmp = self._tmp.take();
        let (dir, secrets) = (self.dir.clone(), Arc::clone(&self.secrets));
        let extra: Vec<(String, Arc<FakeDb>)> = self
            .connector
            .dbs
            .lock()
            .unwrap()
            .iter()
            .map(|(k, v)| (k.clone(), Arc::clone(v)))
            .collect();
        drop(self);
        let mut next = Self::build_with(Some(dir), tune, false, Some(secrets)).await;
        for (key, db) in extra {
            next.connector.add(&key, db);
        }
        next._tmp = tmp;
        next
    }

    pub async fn build_with(
        dir: Option<PathBuf>,
        tune: impl FnOnce(&mut ServiceOptions),
        agent_leaves_device: bool,
        secrets: Option<Arc<MemorySecrets>>,
    ) -> Self {
        let tmp = if dir.is_none() {
            Some(tempfile::tempdir().unwrap())
        } else {
            None
        };
        let dir = dir.unwrap_or_else(|| tmp.as_ref().unwrap().path().to_path_buf());
        let mut dbs = HashMap::new();
        for id in [LOCAL, SANDBOX, PROD, OTHER] {
            dbs.insert(id.to_owned(), FakeDb::new(id));
        }
        let connector = FakeConnector::new(dbs.clone());
        let mut options = fast_options(connector.clone());
        let probe = TestProbe::new();
        options.host_keys = probe.clone();
        options.setup.check_deadline_ms = 3000;
        tune(&mut options);
        let secrets = secrets.unwrap_or_else(|| Arc::new(MemorySecrets::new()));
        let setup_host = Arc::new(TestSetupHost::default());
        let help = Arc::new(TestHelpHost::default());
        let clock = TestClock::new();
        let confirm = TestConfirmation::new(true);
        let provider = Arc::new(ScriptProvider {
            id: PROVIDER,
            name: "Script",
            script: Arc::new(Mutex::new(idle_script())),
            leaves_device: agent_leaves_device,
            choice: Some(ProgramChoice::default()),
        });
        let other_provider = Arc::new(ScriptProvider {
            id: OTHER_PROVIDER,
            name: "Other script",
            script: Arc::clone(&provider.script),
            leaves_device: agent_leaves_device,
            choice: None,
        });
        // Pairing names this program. No test starts it.
        let gateway = Gateway::open(&dir)
            .await
            .with_tool_server(std::env::current_exe().unwrap());
        let config = ServiceConfig {
            data_dir: dir.clone(),
            app_version: "1.2.3".into(),
            clock: clock.clone(),
            agent_clock: clock.clone(),
            projects: vec![
                Project {
                    id: PROJECT.into(),
                    name: "Test".into(),
                    default_connection_id: Some(LOCAL.into()),
                    sample_data: true,
                },
                // Sorts before "Test" by name, so a name sort would put it first.
                Project {
                    id: OTHER_PROJECT.into(),
                    name: "Alpha".into(),
                    default_connection_id: Some(OTHER.into()),
                    sample_data: false,
                },
            ],
            connections: vec![
                seed(LOCAL, Environment::Local, true),
                seed(SANDBOX, Environment::Sandbox, false),
                seed(PROD, Environment::Production, true),
                ConnectionSeed {
                    project_id: OTHER_PROJECT.into(),
                    ..seed(OTHER, Environment::Local, false)
                },
            ],
            providers: vec![provider.clone(), other_provider],
            confirmation: confirm.clone(),
            help: help.clone(),
            setup: SetupConfig::new(secrets.clone(), setup_host.clone(), setup_host.clone()),
            gateway: Arc::new(gateway),
        };
        let service = Service::start_with(config, options.clone()).await.unwrap();
        let (session, rx) = service.open_session();
        let setup = service.open_setup_session();
        Self {
            service,
            session,
            rx,
            clock,
            confirm,
            provider,
            dbs,
            dir,
            _tmp: tmp,
            options,
            connector,
            secrets,
            setup_host,
            help,
            probe,
            setup,
        }
    }

    pub async fn req(&self, request: Request) -> Result<Response, ServiceError> {
        let envelope = RequestEnvelope {
            protocol: PROTOCOL_VERSION,
            request_id: format!("req-{}", next_number()),
            request,
        };
        match self.session.handle(envelope).await.outcome {
            Outcome::Ok { response } => Ok(*response),
            Outcome::Error { error } => Err(error),
        }
    }

    /// As the review window asks.
    pub async fn review(&self, request: ReviewRequest) -> Result<ReviewResponse, ServiceError> {
        let envelope = ReviewRequestEnvelope {
            protocol: PROTOCOL_VERSION,
            request_id: format!("rev-{}", next_number()),
            request,
        };
        let answer = self.service.open_review_session().handle(envelope).await;
        match answer.outcome {
            ReviewOutcome::Ok { response } => Ok(*response),
            ReviewOutcome::Error { error } => Err(error),
        }
    }

    pub fn db(&self, id: &str) -> Arc<FakeDb> {
        Arc::clone(&self.dbs[id])
    }

    pub fn agent_actor(&self, thread: &ThreadId) -> Actor {
        Actor::Agent {
            provider_id: PROVIDER.into(),
            thread_id: thread.clone(),
        }
    }

    pub async fn thread(&self) -> ThreadId {
        match self
            .req(Request::CreateThread {
                project_id: PROJECT.into(),
                title: None,
            })
            .await
            .unwrap()
        {
            Response::CreateThread { thread } => thread.id,
            other => panic!("{other:?}"),
        }
    }

    pub async fn artifact(&self, connection: &str) -> mirno_contracts::Artifact {
        match self
            .req(Request::CreateArtifact {
                connection_id: connection.into(),
                thread_id: None,
                title: "T".into(),
                sql: "select id, name from accounts".into(),
                params: vec![],
            })
            .await
            .unwrap()
        {
            Response::CreateArtifact { artifact } => artifact,
            other => panic!("{other:?}"),
        }
    }

    pub async fn run(
        &self,
        artifact: &mirno_contracts::ArtifactId,
        sql: &str,
    ) -> Result<(mirno_contracts::QueryId, u32), ServiceError> {
        self.run_with(artifact, sql, vec![]).await
    }

    pub async fn run_with(
        &self,
        artifact: &mirno_contracts::ArtifactId,
        sql: &str,
        params: Vec<mirno_contracts::QueryParam>,
    ) -> Result<(mirno_contracts::QueryId, u32), ServiceError> {
        match self
            .req(Request::RunArtifact {
                artifact_id: artifact.clone(),
                sql: sql.into(),
                params,
            })
            .await?
        {
            Response::RunArtifact { query_id, version } => Ok((query_id, version)),
            other => panic!("{other:?}"),
        }
    }
}

fn next_number() -> String {
    static N: AtomicUsize = AtomicUsize::new(0);
    N.fetch_add(1, Ordering::SeqCst).to_string()
}
