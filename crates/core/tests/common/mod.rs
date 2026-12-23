#![allow(
    dead_code,
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "test support"
)]

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use mirno_agents::{AgentProvider, Prompt, ProviderEvent, ToolHost};
use mirno_contracts::{
    AccessRequest, Actor, AgentEvent, Capabilities, Capability, CatalogColumn, CatalogForeignKey,
    CatalogIndex, CatalogTable, Cell, ColumnType, ConnectionId, Dialect, Environment, ErrorCode,
    ExplainNode, FilePurpose, Outcome, PROTOCOL_VERSION, Project, Provider, ProviderCapabilities,
    ProviderStatus, QueryEvent, QueryParam, RelationKind, Request, RequestEnvelope, Response,
    ResultColumn, ServiceError, ServiceEvent, ThreadId, TruncationReason, TurnOutcome,
    defaults::defaults,
};
use mirno_core::{
    AccessPrompt, ClientSession, Clock, ConnectionSeed, Connector, HostKeyProbe, LoweringPrompt,
    MemorySecrets, ObservedHostKey, RemovalPrompt, Service, ServiceConfig, ServiceOptions,
    SetupConfig, SetupHost, SetupSession, SetupTarget, TrustedConfirmation,
};
use mirno_drivers::{
    CancelHandle, Credentials, DriverError, DriverEvent, Endpoint, QueryStats, ReadQuery,
    ServerIdentity, Session, SessionRole,
};
use std::{
    collections::{HashMap, VecDeque},
    future::Future,
    path::PathBuf,
    pin::Pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Notify, mpsc, watch};

pub const PROJECT: &str = "prj_test";
pub const LOCAL: &str = "con_local";
pub const SANDBOX: &str = "con_sandbox";
pub const PROD: &str = "con_prod";
pub const OTHER_PROJECT: &str = "prj_other";
pub const OTHER: &str = "con_other";
pub const PROVIDER: &str = "script";

// ---------- clock ----------

pub struct TestClock(pub Mutex<DateTime<Utc>>);

impl TestClock {
    pub fn new() -> Arc<Self> {
        Arc::new(Self(Mutex::new("2026-12-22T09:00:00Z".parse().unwrap())))
    }
    pub fn advance(&self, seconds: i64) {
        let mut now = self.0.lock().unwrap();
        *now += chrono::Duration::seconds(seconds);
    }
}

impl Clock for TestClock {
    fn now(&self) -> DateTime<Utc> {
        *self.0.lock().unwrap()
    }
}

// ---------- fake database ----------

#[derive(Clone)]
pub enum Behavior {
    /// `delay` before the first batch, then `rows` rows of `[id, name]`.
    Rows {
        rows: usize,
        delay: Duration,
    },
    Hang,
    /// Ignores cancellation for this long, like an engine that is slow to stop.
    Deaf(Duration),
    Panic,
    Fail(DriverError),
}

pub type BehaviorFn = Box<dyn Fn(&str) -> Behavior + Send + Sync>;

pub struct FakeDb {
    pub fingerprint: Mutex<String>,
    pub behavior: Mutex<BehaviorFn>,
    pub catalog: Mutex<Vec<CatalogTable>>,
    pub executed: Mutex<Vec<String>>,
    pub scopes: Mutex<Vec<mirno_drivers::ReadScope>>,
    pub connects: AtomicUsize,
    /// Sessions that are open right now.
    pub open: AtomicUsize,
    /// The server has closed every session up to this one.
    pub closed_up_to: AtomicUsize,
    pub tag: String,
    pub safe_reads: Mutex<Capability>,
}

impl FakeDb {
    pub fn new(tag: &str) -> Arc<Self> {
        Arc::new(Self {
            fingerprint: Mutex::new(format!("fp-{tag}")),
            behavior: Mutex::new(Box::new(|_| Behavior::Rows {
                rows: 3,
                delay: Duration::ZERO,
            })),
            catalog: Mutex::new(default_catalog()),
            executed: Mutex::new(Vec::new()),
            scopes: Mutex::new(Vec::new()),
            connects: AtomicUsize::new(0),
            open: AtomicUsize::new(0),
            closed_up_to: AtomicUsize::new(0),
            tag: tag.to_owned(),
            safe_reads: Mutex::new(Capability::Available),
        })
    }
    pub fn set_behavior(&self, f: impl Fn(&str) -> Behavior + Send + Sync + 'static) {
        *self.behavior.lock().unwrap() = Box::new(f);
    }
    /// Leaves a table out of the definitions, as an engine does when the account may not read it.
    pub fn hide_table(&self, name: &str) {
        self.catalog.lock().unwrap().retain(|t| t.name != name);
    }
    pub fn executed(&self) -> Vec<String> {
        self.executed.lock().unwrap().clone()
    }
}

pub fn column(name: &str, ty: &str) -> CatalogColumn {
    CatalogColumn {
        name: name.into(),
        database_type: ty.into(),
        nullable: true,
        primary_key_position: None,
        generated: false,
        restricted: false,
        comment: None,
    }
}

pub fn default_catalog() -> Vec<CatalogTable> {
    let table = |name: &str, kind: RelationKind, cols: Vec<CatalogColumn>| CatalogTable {
        schema: "main".into(),
        name: name.into(),
        kind,
        columns: cols,
        indexes: Vec::<CatalogIndex>::new(),
        foreign_keys: Vec::<CatalogForeignKey>::new(),
        triggers: vec![],
        approximate_rows: Some(10),
        comment: None,
    };
    vec![
        table(
            "accounts",
            RelationKind::Table,
            vec![
                column("id", "INTEGER"),
                column("email", "TEXT"),
                column("country", "TEXT"),
                column("recovery_code", "TEXT"),
            ],
        ),
        table(
            "events",
            RelationKind::Table,
            vec![column("id", "INTEGER"), column("account_id", "INTEGER")],
        ),
        table(
            "v_accounts",
            RelationKind::View,
            vec![column("id", "INTEGER"), column("code", "TEXT")],
        ),
    ]
}

fn on() -> Capability {
    Capability::Available
}

pub struct FakeSession {
    /// Counts from one, in the order the sessions were opened.
    number: usize,
    db: Arc<FakeDb>,
    identity: ServerIdentity,
    cancel: Arc<CancelNotify>,
}

impl Drop for FakeSession {
    fn drop(&mut self) {
        self.db.open.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct CancelNotify {
    notify: Notify,
    flag: AtomicBool,
}

#[async_trait]
impl CancelHandle for CancelNotify {
    async fn cancel(&self) -> bool {
        self.flag.store(true, Ordering::SeqCst);
        self.notify.notify_waiters();
        true
    }
}

impl CancelNotify {
    async fn cancelled(&self) {
        if self.flag.load(Ordering::SeqCst) {
            return;
        }
        let waiting = self.notify.notified();
        tokio::pin!(waiting);
        waiting.as_mut().enable();
        if self.flag.load(Ordering::SeqCst) {
            return;
        }
        waiting.await;
    }
}

fn stopped() -> DriverError {
    DriverError::new(ErrorCode::Cancelled, "Stopped.")
}

#[async_trait]
impl Session for FakeSession {
    fn identity(&self) -> &ServerIdentity {
        &self.identity
    }
    fn capabilities(&self) -> Capabilities {
        Capabilities {
            introspection: on(),
            cancellation: on(),
            safe_reads: self.db.safe_reads.lock().unwrap().clone(),
            explain: on(),
            transactional_writes: Capability::disabled("Not in this build."),
            recovery: Capability::disabled("Not in this build."),
        }
    }
    fn cancel_handle(&self) -> Arc<dyn CancelHandle> {
        self.cancel.clone()
    }
    async fn verify_identity(&mut self) -> Result<(), DriverError> {
        if self.number <= self.db.closed_up_to.load(Ordering::SeqCst) {
            return Err(
                DriverError::new(ErrorCode::ConnectionFailed, "The server closed it.")
                    .session_lost(),
            );
        }
        let current = self.db.fingerprint.lock().unwrap().clone();
        if current == self.identity.fingerprint {
            Ok(())
        } else {
            Err(
                DriverError::new(ErrorCode::IdentityMismatch, "The database changed.")
                    .session_lost(),
            )
        }
    }
    async fn query(
        &mut self,
        query: ReadQuery,
        sink: mpsc::Sender<DriverEvent>,
    ) -> Result<QueryStats, DriverError> {
        self.db.executed.lock().unwrap().push(query.sql.clone());
        self.db.scopes.lock().unwrap().push(query.scope.clone());
        let behavior = (self.db.behavior.lock().unwrap())(&query.sql);
        let started = std::time::Instant::now();
        match behavior {
            Behavior::Panic => panic!("fake driver panic"),
            Behavior::Fail(error) => Err(error),
            Behavior::Deaf(duration) => {
                sink.send(DriverEvent::Columns(result_columns()))
                    .await
                    .map_err(|_| stopped())?;
                tokio::time::sleep(duration).await;
                Err(stopped())
            }
            Behavior::Hang => {
                sink.send(DriverEvent::Columns(result_columns()))
                    .await
                    .map_err(|_| stopped())?;
                self.cancel.cancelled().await;
                Err(stopped())
            }
            Behavior::Rows { rows, delay } => {
                if !delay.is_zero() {
                    tokio::select! {
                        () = tokio::time::sleep(delay) => {}
                        () = self.cancel.cancelled() => return Err(stopped()),
                    }
                }
                sink.send(DriverEvent::Columns(result_columns()))
                    .await
                    .map_err(|_| stopped())?;
                let per = query.batch_rows.max(1) as usize;
                let tag = self.db.tag.clone();
                let all: Vec<Vec<Cell>> = (0..rows)
                    .map(|i| vec![Cell::int(i as i64), Cell::text(format!("{tag}-{i}"))])
                    .collect();
                let mut sent = 0u32;
                for chunk in all.chunks(per) {
                    tokio::select! {
                        r = sink.send(DriverEvent::Rows(chunk.to_vec())) => r.map_err(|_| stopped())?,
                        () = self.cancel.cancelled() => return Err(stopped()),
                    }
                    sent += chunk.len() as u32;
                }
                let truncated =
                    (rows as u32 > query.max_rows).then_some(TruncationReason::RowLimit);
                Ok(QueryStats {
                    rows: sent,
                    elapsed: started.elapsed(),
                    truncated,
                })
            }
        }
    }
    async fn catalog(&mut self, _timeout: Duration) -> Result<Vec<CatalogTable>, DriverError> {
        Ok(self.db.catalog.lock().unwrap().clone())
    }
    async fn explain(
        &mut self,
        sql: String,
        _params: Vec<QueryParam>,
        _scope: mirno_drivers::ReadScope,
        _timeout: Duration,
    ) -> Result<(Vec<ExplainNode>, String), DriverError> {
        let node = ExplainNode {
            label: "SCAN".into(),
            detail: Some(sql),
            estimated_cost: None,
            estimated_rows: None,
            children: vec![],
        };
        Ok((vec![node], "SCAN accounts".into()))
    }
}

pub fn result_columns() -> Vec<ResultColumn> {
    vec![
        ResultColumn {
            id: "c0".into(),
            name: "id".into(),
            column_type: ColumnType::Int,
            database_type: "INTEGER".into(),
        },
        ResultColumn {
            id: "c1".into(),
            name: "name".into(),
            column_type: ColumnType::Text,
            database_type: "TEXT".into(),
        },
    ]
}

/// Finds a fake database by the file path or by `host:port`.
pub fn endpoint_key(endpoint: &Endpoint) -> String {
    match endpoint {
        Endpoint::Sqlite { path } => path.to_string_lossy().to_string(),
        Endpoint::Postgres(server) | Endpoint::Mysql(server) => {
            format!("{}:{}", server.host, server.port)
        }
    }
}

pub struct FakeConnector {
    pub dbs: Mutex<HashMap<String, Arc<FakeDb>>>,
    /// Connection attempts to these keys fail with the given error.
    pub failures: Mutex<HashMap<String, DriverError>>,
    /// What every attempt saw: the key, the role and the password, for tests that check it.
    pub attempts: Mutex<Vec<(String, SessionRole, Option<String>)>>,
    /// Connecting waits for this many milliseconds first.
    pub delay_ms: AtomicUsize,
}

impl FakeConnector {
    pub fn new(dbs: HashMap<String, Arc<FakeDb>>) -> Arc<Self> {
        Arc::new(Self {
            dbs: Mutex::new(dbs),
            failures: Mutex::new(HashMap::new()),
            attempts: Mutex::new(Vec::new()),
            delay_ms: AtomicUsize::new(0),
        })
    }
    pub fn add(&self, key: &str, db: Arc<FakeDb>) {
        self.dbs.lock().unwrap().insert(key.to_owned(), db);
    }
}

#[async_trait]
impl Connector for FakeConnector {
    async fn connect(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        role: SessionRole,
    ) -> Result<Box<dyn Session>, DriverError> {
        let key = endpoint_key(endpoint);
        self.attempts.lock().unwrap().push((
            key.clone(),
            role,
            credentials.password.as_ref().map(|p| p.expose().to_owned()),
        ));
        let delay = self.delay_ms.load(Ordering::SeqCst);
        if delay > 0 {
            tokio::time::sleep(Duration::from_millis(delay as u64)).await;
        }
        if let Some(error) = self.failures.lock().unwrap().get(&key) {
            return Err(error.clone());
        }
        let db = self.dbs.lock().unwrap().get(&key).cloned().ok_or_else(|| {
            DriverError::new(ErrorCode::ConnectionFailed, "No such fake database.")
        })?;
        let number = db.connects.fetch_add(1, Ordering::SeqCst) + 1;
        db.open.fetch_add(1, Ordering::SeqCst);
        let identity = ServerIdentity {
            fingerprint: db.fingerprint.lock().unwrap().clone(),
            server_version: "fake 1".into(),
            database: "main".into(),
        };
        Ok(Box::new(FakeSession {
            number,
            db: Arc::clone(&db),
            identity,
            cancel: Arc::new(CancelNotify {
                notify: Notify::new(),
                flag: AtomicBool::new(false),
            }),
        }))
    }
}

// ---------- confirmation ----------

pub struct TestConfirmation {
    pub answer: AtomicBool,
    pub gated: AtomicBool,
    pub release: Notify,
    pub entered: Notify,
    pub prompts: Mutex<Vec<AccessPrompt>>,
    /// Answer to removals and to lowering an environment.
    pub allow_changes: AtomicBool,
    pub removals: Mutex<Vec<RemovalPrompt>>,
    pub lowerings: Mutex<Vec<LoweringPrompt>>,
}

impl TestConfirmation {
    pub fn new(answer: bool) -> Arc<Self> {
        Arc::new(Self {
            answer: AtomicBool::new(answer),
            gated: AtomicBool::new(false),
            release: Notify::new(),
            entered: Notify::new(),
            prompts: Mutex::new(Vec::new()),
            allow_changes: AtomicBool::new(true),
            removals: Mutex::new(Vec::new()),
            lowerings: Mutex::new(Vec::new()),
        })
    }
    pub fn prompt_count(&self) -> usize {
        self.prompts.lock().unwrap().len()
    }
}

#[async_trait]
impl TrustedConfirmation for TestConfirmation {
    async fn confirm_access(&self, prompt: AccessPrompt) -> bool {
        self.prompts.lock().unwrap().push(prompt);
        if self.gated.load(Ordering::SeqCst) {
            self.entered.notify_one();
            self.release.notified().await;
        }
        self.answer.load(Ordering::SeqCst)
    }

    async fn confirm_removal(&self, prompt: RemovalPrompt) -> bool {
        self.removals.lock().unwrap().push(prompt);
        self.allow_changes.load(Ordering::SeqCst)
    }

    async fn confirm_lowering(&self, prompt: LoweringPrompt) -> bool {
        self.lowerings.lock().unwrap().push(prompt);
        self.allow_changes.load(Ordering::SeqCst)
    }
}

// ---------- setup host ----------

#[derive(Default)]
pub struct TestSetupHost {
    pub opened: Mutex<Vec<SetupTarget>>,
    pub chosen: Mutex<VecDeque<Option<PathBuf>>>,
}

#[async_trait]
impl SetupHost for TestSetupHost {
    async fn open_setup_window(&self, target: SetupTarget) -> Result<(), ServiceError> {
        self.opened.lock().unwrap().push(target);
        Ok(())
    }
    async fn choose_file(&self, _purpose: FilePurpose) -> Result<Option<PathBuf>, ServiceError> {
        Ok(self.chosen.lock().unwrap().pop_front().flatten())
    }
}

pub struct TestProbe {
    pub answer: Mutex<Result<ObservedHostKey, DriverError>>,
    pub calls: AtomicUsize,
}

impl TestProbe {
    pub const FINGERPRINT: &'static str = "SHA256:AbCdEfGhIjKlMnOpQrStUvWxYz0123456789+/AbCdE";
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            answer: Mutex::new(Ok(ObservedHostKey {
                algorithm: "ssh-ed25519".into(),
                fingerprint: Self::FINGERPRINT.into(),
            })),
            calls: AtomicUsize::new(0),
        })
    }
}

#[async_trait]
impl HostKeyProbe for TestProbe {
    async fn probe(&self, _host: &str, _port: u16) -> Result<ObservedHostKey, DriverError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        self.answer.lock().unwrap().clone()
    }
}

// ---------- scripted provider ----------

pub type Script = Arc<
    dyn Fn(
            Prompt,
            Arc<dyn ToolHost>,
            mpsc::Sender<ProviderEvent>,
            watch::Receiver<bool>,
        ) -> Pin<Box<dyn Future<Output = Result<TurnOutcome, ServiceError>> + Send>>
        + Send
        + Sync,
>;

pub struct ScriptProvider {
    pub script: Mutex<Script>,
    pub leaves_device: bool,
}

#[async_trait]
impl AgentProvider for ScriptProvider {
    async fn discover(&self) -> Provider {
        Provider {
            id: PROVIDER.into(),
            name: "Script".into(),
            status: ProviderStatus::Ready {
                version: "1".into(),
            },
            capabilities: ProviderCapabilities {
                resume: false,
                partial_text: true,
                interrupt: true,
                isolated: true,
            },
            leaves_device: self.leaves_device,
            models: vec![],
            disclosure: None,
        }
    }
    async fn prompt(
        &self,
        prompt: Prompt,
        tools: Arc<dyn ToolHost>,
        events: mpsc::Sender<ProviderEvent>,
        stop: watch::Receiver<bool>,
    ) -> Result<TurnOutcome, ServiceError> {
        let script = self.script.lock().unwrap().clone();
        script(prompt, tools, events, stop).await
    }
    async fn shutdown(&self) {}
}

// ---------- harness ----------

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
        endpoint_label: format!("{id}.db"),
        database: "main".into(),
        schema: None,
        snapshot_at: None,
        restricted_columns: if restricted {
            vec![("accounts".into(), "recovery_code".into())]
        } else {
            vec![]
        },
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
    pub async fn restart(mut self) -> Self {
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
        let mut next = Self::build_with(Some(dir), |_| {}, false, Some(secrets)).await;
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
        let clock = TestClock::new();
        let confirm = TestConfirmation::new(true);
        let provider = Arc::new(ScriptProvider {
            script: Mutex::new(idle_script()),
            leaves_device: agent_leaves_device,
        });
        let config = ServiceConfig {
            data_dir: dir.clone(),
            app_version: "test".into(),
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
            providers: vec![provider.clone()],
            confirmation: confirm.clone(),
            setup: SetupConfig::new(secrets.clone(), setup_host.clone()),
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
            probe,
            setup,
        }
    }

    pub async fn req(&self, request: Request) -> Result<Response, ServiceError> {
        let envelope = RequestEnvelope {
            protocol: PROTOCOL_VERSION,
            request_id: format!("req-{}", uuid_like()),
            request,
        };
        match self.session.handle(envelope).await.outcome {
            Outcome::Ok { response } => Ok(*response),
            Outcome::Error { error } => Err(error),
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
        match self
            .req(Request::RunArtifact {
                artifact_id: artifact.clone(),
                sql: sql.into(),
                params: vec![],
            })
            .await?
        {
            Response::RunArtifact { query_id, version } => Ok((query_id, version)),
            other => panic!("{other:?}"),
        }
    }
}

fn uuid_like() -> String {
    static N: AtomicUsize = AtomicUsize::new(0);
    N.fetch_add(1, Ordering::SeqCst).to_string()
}

/// Everything one query emitted, up to and including its terminal event.
#[derive(Debug, Default)]
pub struct Seen {
    pub started: Option<QueryEvent>,
    pub batches: Vec<u32>,
    pub terminals: Vec<QueryEvent>,
}

pub fn is_terminal(event: &QueryEvent) -> bool {
    matches!(
        event,
        QueryEvent::Finished { .. } | QueryEvent::Cancelled { .. } | QueryEvent::Failed { .. }
    )
}

/// Reads events until the query's terminal event, acknowledging batches when asked.
pub async fn watch_query(
    rx: &mut mpsc::Receiver<ServiceEvent>,
    session: Option<&ClientSession>,
    query: &mirno_contracts::QueryId,
    ack: bool,
) -> Seen {
    let mut seen = Seen::default();
    loop {
        let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("timed out waiting for a query event")
            .expect("event channel closed");
        let ServiceEvent::Query { event } = event else {
            continue;
        };
        match &event {
            QueryEvent::Started { query_id, .. } if query_id == query => {
                seen.started = Some(event.clone())
            }
            QueryEvent::Batch {
                query_id, sequence, ..
            } if query_id == query => {
                seen.batches.push(*sequence);
                if ack {
                    let session = session.expect("session needed to acknowledge");
                    let envelope = RequestEnvelope {
                        protocol: PROTOCOL_VERSION,
                        request_id: "ack".into(),
                        request: Request::AcknowledgeBatch {
                            query_id: query.clone(),
                            sequence: *sequence,
                        },
                    };
                    session.handle(envelope).await;
                }
            }
            e if is_terminal(e) && terminal_id(e) == query => {
                seen.terminals.push(event.clone());
                break;
            }
            _ => {}
        }
    }
    seen
}

pub fn terminal_id(event: &QueryEvent) -> &mirno_contracts::QueryId {
    match event {
        QueryEvent::Finished { query_id, .. }
        | QueryEvent::Cancelled { query_id, .. }
        | QueryEvent::Failed { query_id, .. } => query_id,
        _ => panic!("not terminal"),
    }
}

/// Drains whatever is already queued, returning terminal events for `query`.
pub async fn extra_terminals(
    rx: &mut mpsc::Receiver<ServiceEvent>,
    query: &mirno_contracts::QueryId,
) -> usize {
    tokio::time::sleep(Duration::from_millis(150)).await;
    let mut n = 0;
    while let Ok(event) = rx.try_recv() {
        if let ServiceEvent::Query { event } = event
            && is_terminal(&event)
            && terminal_id(&event) == query
        {
            n += 1;
        }
    }
    n
}

pub async fn next_access_request(rx: &mut mpsc::Receiver<ServiceEvent>) -> AccessRequest {
    loop {
        let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("timed out")
            .expect("closed");
        if let ServiceEvent::Agent {
            event: AgentEvent::AccessRequested { request, .. },
        } = event
        {
            return request;
        }
    }
}

pub async fn wait_turn_finished(
    rx: &mut mpsc::Receiver<ServiceEvent>,
) -> (TurnOutcome, Option<ServiceError>) {
    loop {
        let event = tokio::time::timeout(Duration::from_secs(10), rx.recv())
            .await
            .expect("timed out")
            .expect("closed");
        if let ServiceEvent::Agent {
            event: AgentEvent::TurnFinished { outcome, error, .. },
        } = event
        {
            return (outcome, error);
        }
    }
}

pub fn max_rows() -> u32 {
    defaults().limits.agent.max_rows
}
