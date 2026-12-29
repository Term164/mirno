//! A database that answers as a test tells it to.

use async_trait::async_trait;
use mirno_contracts::{
    Capabilities, Capability, CatalogColumn, CatalogForeignKey, CatalogIndex, CatalogTable, Cell,
    ColumnType, DatabaseObjects, DefinedObject, ErrorCode, ExplainNode, RelationKind, ResultColumn,
    TruncationReason,
};
use mirno_core::Connector;
use mirno_drivers::{
    AccountGoal, AccountMaker, AccountStatements, CancelHandle, ChangeRequest, ChangeSet,
    ChangeWriter, Compared, Credentials, DriverError, DriverEvent, Endpoint, QueryStats, ReadQuery,
    Resolved, RowBatch, ServerIdentity, Session, SessionRole, WriteLimits, WriteRights,
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Notify, mpsc, watch};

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
    /// Reading the table definitions fails with this.
    pub catalog_failure: Mutex<Option<DriverError>>,
    pub objects: Mutex<DatabaseObjects>,
    pub definitions: Mutex<Vec<(DefinedObject, String)>>,
    pub executed: Mutex<Vec<String>>,
    /// How many statements have started. `wait_executed` waits on it.
    started: watch::Sender<usize>,
    /// Each statement when it started and when it ended, in the order that happened.
    pub log: Mutex<Vec<String>>,
    pub scopes: Mutex<Vec<mirno_drivers::ReadScope>>,
    pub connects: AtomicUsize,
    /// Sessions that are open right now.
    pub open: AtomicUsize,
    /// The server has closed every session up to this one.
    pub closed_up_to: AtomicUsize,
    pub tag: String,
    pub safe_reads: Mutex<Capability>,
    pub writes: Mutex<Capability>,
    /// What the server lists as its databases.
    pub databases: Mutex<Option<Vec<String>>>,
    /// The database it says it is.
    pub name: Mutex<String>,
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
            catalog_failure: Mutex::new(None),
            objects: Mutex::default(),
            definitions: Mutex::default(),
            executed: Mutex::new(Vec::new()),
            started: watch::channel(0).0,
            log: Mutex::new(Vec::new()),
            scopes: Mutex::new(Vec::new()),
            connects: AtomicUsize::new(0),
            open: AtomicUsize::new(0),
            closed_up_to: AtomicUsize::new(0),
            tag: tag.to_owned(),
            safe_reads: Mutex::new(Capability::Available),
            writes: Mutex::new(Capability::disabled("Not in this build.")),
            databases: Mutex::default(),
            name: Mutex::new("main".into()),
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
    /// Waits until this many statements have started, which is when one that hangs is running.
    pub async fn wait_executed(&self, count: usize) {
        let mut started = self.started.subscribe();
        tokio::time::timeout(Duration::from_secs(10), started.wait_for(|n| *n >= count))
            .await
            .expect("the statement never started")
            .expect("the database is gone");
    }
    pub fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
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
        choices: Vec::new(),
        column_type: ColumnType::Unknown,
        has_default: false,
    }
}

pub fn default_catalog() -> Vec<CatalogTable> {
    let table = |name: &str, kind: RelationKind, cols: Vec<CatalogColumn>| CatalogTable {
        has_restricted_columns: false,
        schema: "main".into(),
        name: name.into(),
        kind,
        columns: cols,
        indexes: Vec::<CatalogIndex>::new(),
        foreign_keys: Vec::<CatalogForeignKey>::new(),
        triggers: vec![],
        checks: Vec::new(),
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
    maker: Option<AccountMaker>,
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

/// Notes that a statement ended, however it ended.
struct LogEnd {
    db: Arc<FakeDb>,
    sql: String,
}

impl Drop for LogEnd {
    fn drop(&mut self) {
        self.db
            .log
            .lock()
            .unwrap()
            .push(format!("end {}", self.sql));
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
        let writes = self.db.writes.lock().unwrap().clone();
        Capabilities {
            introspection: on(),
            cancellation: on(),
            safe_reads: match self.maker {
                Some(_) => Capability::disabled(MAKER_REFUSED),
                None => self.db.safe_reads.lock().unwrap().clone(),
            },
            explain: on(),
            transactional_writes: writes.clone(),
            recovery: writes,
        }
    }
    fn account_maker(&self) -> Option<AccountMaker> {
        self.maker.clone()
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
    async fn resolve_change(&mut self, request: ChangeRequest) -> Result<Resolved, DriverError> {
        self.db.scopes.lock().unwrap().push(request.scope);
        Ok(Resolved::Refused {
            reason: "A fake database has no rows to change.".into(),
        })
    }
    async fn compare_change(
        &mut self,
        _set: ChangeSet,
        _value_max_bytes: usize,
        _timeout: Duration,
    ) -> Result<Compared, DriverError> {
        Ok(Compared::Rows(Vec::new()))
    }
    async fn query(
        &mut self,
        query: ReadQuery,
        sink: mpsc::Sender<DriverEvent>,
    ) -> Result<QueryStats, DriverError> {
        self.db.executed.lock().unwrap().push(query.sql.clone());
        self.db.scopes.lock().unwrap().push(query.scope.clone());
        self.db.started.send_modify(|n| *n += 1);
        self.db
            .log
            .lock()
            .unwrap()
            .push(format!("start {}", query.sql));
        let _ended = LogEnd {
            db: Arc::clone(&self.db),
            sql: query.sql.clone(),
        };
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
                        r = sink.send(DriverEvent::Rows(RowBatch { rows: chunk.to_vec(), long: Vec::new() })) => r.map_err(|_| stopped())?,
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
        match self.db.catalog_failure.lock().unwrap().clone() {
            Some(error) => Err(error),
            None => Ok(self.db.catalog.lock().unwrap().clone()),
        }
    }
    async fn databases(&mut self, _timeout: Duration) -> Result<Option<Vec<String>>, DriverError> {
        Ok(self.db.databases.lock().unwrap().clone())
    }
    async fn objects(&mut self, _timeout: Duration) -> Result<DatabaseObjects, DriverError> {
        Ok(self.db.objects.lock().unwrap().clone())
    }
    async fn definition(
        &mut self,
        object: DefinedObject,
        _timeout: Duration,
    ) -> Result<Option<String>, DriverError> {
        let definitions = self.db.definitions.lock().unwrap();
        Ok(definitions
            .iter()
            .find(|(known, _)| *known == object)
            .map(|(_, sql)| sql.clone()))
    }
    async fn explain(
        &mut self,
        request: mirno_drivers::ExplainRequest,
    ) -> Result<mirno_drivers::Plan, DriverError> {
        let node = ExplainNode {
            label: "SCAN".into(),
            detail: Some(request.sql),
            estimated_cost: None,
            estimated_rows: None,
            children: vec![],
        };
        Ok(mirno_drivers::Plan {
            nodes: vec![node],
            raw: "SCAN accounts".into(),
        })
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

/// Why no agent uses an account that can make others.
pub const MAKER_REFUSED: &str = "This account can change data.";

/// Statements about accounts that a fake server was given.
#[derive(Debug, Clone)]
pub struct AccountRun {
    /// Who was signed in.
    pub user: String,
    pub password: Option<String>,
    pub account: String,
    pub sql: Vec<String>,
    pub goal: AccountGoal,
}

pub struct FakeConnector {
    /// The accounts that can make others.
    pub makers: Mutex<HashMap<String, AccountMaker>>,
    pub account_runs: Mutex<Vec<AccountRun>>,
    /// Statements about an account whose name starts like this fail.
    pub account_refusal: Mutex<Option<(String, DriverError)>>,
    pub dbs: Mutex<HashMap<String, Arc<FakeDb>>>,
    /// Connection attempts to these keys fail with the given error.
    pub failures: Mutex<HashMap<String, DriverError>>,
    /// What every attempt saw: the key, the role and the password, for tests that check it.
    pub attempts: Mutex<Vec<(String, SessionRole, Option<String>)>>,
    /// Connecting waits for this many milliseconds first.
    pub delay_ms: AtomicUsize,
    /// How long the service waits for it.
    pub limit_ms: AtomicUsize,
    /// Which accounts for changes were looked at: the user and the password.
    pub change_checks: Mutex<Vec<(String, Option<String>)>>,
    /// How far the account for changes was allowed to go at the last check.
    pub change_rights: Mutex<Option<WriteRights>>,
    /// The next looks at an account for changes find this.
    pub change_refusal: Mutex<Option<DriverError>>,
}

impl FakeConnector {
    pub fn new(dbs: HashMap<String, Arc<FakeDb>>) -> Arc<Self> {
        Arc::new(Self {
            makers: Mutex::default(),
            account_runs: Mutex::default(),
            account_refusal: Mutex::default(),
            dbs: Mutex::new(dbs),
            failures: Mutex::new(HashMap::new()),
            attempts: Mutex::new(Vec::new()),
            delay_ms: AtomicUsize::new(0),
            limit_ms: AtomicUsize::new(300),
            change_checks: Mutex::default(),
            change_rights: Mutex::default(),
            change_refusal: Mutex::default(),
        })
    }
    pub fn add(&self, key: &str, db: Arc<FakeDb>) {
        self.dbs.lock().unwrap().insert(key.to_owned(), db);
    }
}

#[async_trait]
impl Connector for FakeConnector {
    fn connect_limit(&self, _endpoint: &Endpoint) -> Duration {
        Duration::from_millis(self.limit_ms.load(Ordering::SeqCst) as u64)
    }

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
            database: db.name.lock().unwrap().clone(),
        };
        let maker = match endpoint {
            Endpoint::Sqlite { .. } => None,
            Endpoint::Postgres(server) | Endpoint::Mysql(server) => {
                self.makers.lock().unwrap().get(&server.user).cloned()
            }
        };
        Ok(Box::new(FakeSession {
            maker,
            number,
            db: Arc::clone(&db),
            identity,
            cancel: Arc::new(CancelNotify {
                notify: Notify::new(),
                flag: AtomicBool::new(false),
            }),
        }))
    }

    async fn open_writer(
        &self,
        _endpoint: &Endpoint,
        _credentials: &Credentials,
        _expected: &ServerIdentity,
        _rights: WriteRights,
        _set: ChangeSet,
        _limits: WriteLimits,
    ) -> Result<Box<dyn ChangeWriter>, DriverError> {
        panic!("a fake database is never written")
    }

    async fn check_writer(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        _expected: &ServerIdentity,
        rights: WriteRights,
    ) -> Result<(), DriverError> {
        let (Endpoint::Postgres(server) | Endpoint::Mysql(server)) = endpoint else {
            panic!("a file has no accounts");
        };
        self.change_checks.lock().unwrap().push((
            server.user.clone(),
            credentials.password.as_ref().map(|p| p.expose().to_owned()),
        ));
        *self.change_rights.lock().unwrap() = Some(rights);
        self.change_refusal
            .lock()
            .unwrap()
            .clone()
            .map_or(Ok(()), Err)
    }

    async fn run_account_statements(
        &self,
        endpoint: &Endpoint,
        credentials: &Credentials,
        expected: &ServerIdentity,
        statements: &AccountStatements,
    ) -> Result<(), DriverError> {
        let (Endpoint::Postgres(server) | Endpoint::Mysql(server)) = endpoint else {
            panic!("a file has no accounts");
        };
        let db = self.dbs.lock().unwrap()[&endpoint_key(endpoint)].clone();
        assert_eq!(*db.fingerprint.lock().unwrap(), expected.fingerprint);
        self.account_runs.lock().unwrap().push(AccountRun {
            user: server.user.clone(),
            password: credentials.password.as_ref().map(|p| p.expose().to_owned()),
            account: statements.account.clone(),
            sql: statements
                .sql
                .iter()
                .map(|s| s.expose().to_owned())
                .collect(),
            goal: statements.goal.clone(),
        });
        match &*self.account_refusal.lock().unwrap() {
            Some((prefix, error))
                if statements.account.starts_with(prefix)
                    && statements.sql[0].expose().starts_with("CREATE") =>
            {
                Err(error.clone())
            }
            _ => Ok(()),
        }
    }

    async fn finish_interrupted_write(&self, _endpoint: &Endpoint) -> Result<(), DriverError> {
        Ok(())
    }
}
