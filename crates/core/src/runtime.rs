//! Per-connection runtime: sessions, catalog cache, concurrency permits and status.

use crate::{
    ConnectionSeed, Service,
    util::{Guard, internal, same_ignoring_case, stamp, store_error},
};
use mirno_contracts::{
    ArtifactId, Capabilities, Capability, Catalog, CatalogTable, Connection, ConnectionId,
    ConnectionStatus, DraftEndpoint, ErrorCode, NextAction, RelationKind, SecretStates,
    ServiceError, ServiceEvent, Target,
};
use mirno_drivers::{Session, SessionRole};
use mirno_store::{ConnectionRecord, SecretHome};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard, Semaphore};

pub(crate) type Pinned = Arc<AsyncMutex<Option<Box<dyn Session>>>>;

pub(crate) struct RtState {
    pub status: ConnectionStatus,
    pub capabilities: Capabilities,
    pub catalog: Option<Catalog>,
    pub manually_disconnected: bool,
}

/// What is known about a connection the person added, beyond its seed.
#[derive(Debug, Clone)]
pub(crate) struct UserMeta {
    /// As the setup window edits it. Holds no secret.
    pub endpoint: DraftEndpoint,
    /// Moves when credentials change or a different database is accepted.
    pub epoch: u32,
    pub secrets: SecretStates,
    pub password_home: SecretHome,
    pub ssh_passphrase_home: SecretHome,
}

pub(crate) struct ConnRuntime {
    /// Shown to people; the only part of a connection that can change without a new runtime.
    name: Mutex<String>,
    /// Set once this runtime has been replaced or removed. Nothing may start on it afterwards.
    retired: AtomicBool,
    pub user: Option<UserMeta>,
    pub seed: ConnectionSeed,
    pub record: ConnectionRecord,
    /// Lower-case `(table, column)` pairs.
    pub restricted: HashSet<(String, String)>,
    pub permits: Arc<Semaphore>,
    pub max_idle: usize,
    pub state: Mutex<RtState>,
    pub metadata: AsyncMutex<Option<Box<dyn Session>>>,
    pub idle_agents: Mutex<Vec<Box<dyn Session>>>,
    pub consoles: Mutex<HashMap<ArtifactId, Pinned>>,
    pub expected_identity: Mutex<Option<String>>,
}

fn not_connected() -> Capabilities {
    let off = || Capability::disabled("Connect to the database first.");
    Capabilities {
        introspection: off(),
        cancellation: off(),
        safe_reads: off(),
        explain: off(),
        transactional_writes: Capability::disabled("This build cannot change data."),
        recovery: Capability::disabled("This build cannot change data."),
    }
}

impl ConnRuntime {
    pub(crate) fn new(seed: ConnectionSeed, record: ConnectionRecord, permits: usize) -> Self {
        let restricted = seed
            .restricted_columns
            .iter()
            .map(|(t, c)| (t.to_lowercase(), c.to_lowercase()))
            .collect();
        let expected = record.identity_fingerprint.clone();
        Self {
            name: Mutex::new(seed.name.clone()),
            retired: AtomicBool::new(false),
            user: None,
            seed,
            record,
            restricted,
            permits: Arc::new(Semaphore::new(permits.max(1))),
            max_idle: permits.max(1),
            state: Mutex::new(RtState {
                status: ConnectionStatus::Disconnected,
                capabilities: not_connected(),
                catalog: None,
                manually_disconnected: false,
            }),
            metadata: AsyncMutex::new(None),
            idle_agents: Mutex::new(Vec::new()),
            consoles: Mutex::new(HashMap::new()),
            expected_identity: Mutex::new(expected),
        }
    }

    pub(crate) fn with_user(mut self, meta: UserMeta) -> Self {
        self.user = Some(meta);
        self
    }

    pub(crate) fn id(&self) -> &ConnectionId {
        &self.seed.connection_id
    }

    pub(crate) fn name(&self) -> String {
        self.name.guard().clone()
    }

    pub(crate) fn rename(&self, name: &str) {
        *self.name.guard() = name.to_owned();
    }

    /// Ends this runtime's right to start work. Call it under the map lock, then stop what runs.
    pub(crate) fn retire(&self) {
        self.retired.store(true, Ordering::SeqCst);
    }

    pub(crate) fn is_retired(&self) -> bool {
        self.retired.load(Ordering::SeqCst)
    }

    /// The error for work that reached a runtime after it was replaced or removed.
    pub(crate) fn retired_error(&self) -> ServiceError {
        ServiceError::new(
            ErrorCode::TargetChanged,
            format!(
                "{} was reconfigured before the query could start.",
                self.name()
            ),
        )
        .with_action(NextAction::CopyToCurrentRevision)
    }

    pub(crate) fn revision(&self) -> u32 {
        self.record.revision
    }

    /// The schema unqualified names resolve to. SQLite always exposes `main`.
    pub(crate) fn default_schema(&self) -> String {
        match self.seed.dialect {
            mirno_contracts::Dialect::Sqlite => "main".to_owned(),
            mirno_contracts::Dialect::Postgres => self
                .seed
                .schema
                .clone()
                .unwrap_or_else(|| "public".to_owned()),
            mirno_contracts::Dialect::Mysql => self
                .seed
                .schema
                .clone()
                .unwrap_or_else(|| self.seed.database.clone()),
        }
    }

    /// Identifier comparison under the dialect's rules.
    pub(crate) fn same_name(&self, a: &str, b: &str) -> bool {
        match self.seed.dialect {
            mirno_contracts::Dialect::Postgres => a == b,
            _ => a.eq_ignore_ascii_case(b),
        }
    }

    pub(crate) fn target(&self) -> Target {
        Target {
            project_id: self.seed.project_id.clone(),
            connection_id: self.seed.connection_id.clone(),
            revision: self.record.revision,
            database: self.seed.database.clone(),
            schema: Some(self.default_schema()),
        }
    }

    /// Dumps, production and unclassified targets never keep bound values on disk.
    pub(crate) fn persists_values(&self) -> bool {
        !matches!(
            self.seed.environment,
            mirno_contracts::Environment::Production
                | mirno_contracts::Environment::Unclassified
                | mirno_contracts::Environment::ProductionDump
        )
    }

    pub(crate) fn view(&self) -> Connection {
        let state = self.state.guard();
        Connection {
            id: self.seed.connection_id.clone(),
            project_id: self.seed.project_id.clone(),
            name: self.name(),
            environment: self.seed.environment,
            dialect: self.seed.dialect,
            revision: self.record.revision,
            endpoint: self.seed.endpoint_label.clone(),
            database: self.seed.database.clone(),
            schema: match self.seed.dialect {
                mirno_contracts::Dialect::Sqlite => Some(self.default_schema()),
                _ => self.seed.schema.clone(),
            },
            snapshot_at: self.seed.snapshot_at.clone(),
            permission: mirno_policy::permission_for(self.seed.environment),
            user_defined: self.user.is_some(),
            status: state.status.clone(),
            capabilities: state.capabilities.clone(),
        }
    }

    /// A readable error when a password or passphrase the person configured is not available,
    /// for example a session-only secret after a restart.
    pub(crate) fn missing_secret(&self) -> Option<ServiceError> {
        use mirno_contracts::SecretState::{Missing, Unavailable};
        let user = self.user.as_ref()?;
        let (what, state) = if matches!(user.secrets.password, Missing | Unavailable) {
            ("password", user.secrets.password)
        } else if matches!(user.secrets.ssh_passphrase, Missing | Unavailable) {
            ("SSH key passphrase", user.secrets.ssh_passphrase)
        } else {
            return None;
        };
        let message = if state == Unavailable {
            format!(
                "The credential store could not be read, so the {what} for {} is not available. Unlock it, then save this connection again.",
                self.name()
            )
        } else {
            format!(
                "The {what} for {} is not stored. Enter it again in the connection settings.",
                self.name()
            )
        };
        Some(
            ServiceError::new(ErrorCode::ConnectionFailed, message)
                .with_action(NextAction::OpenConnectionSettings),
        )
    }

    pub(crate) fn cached_catalog(&self) -> Option<Catalog> {
        self.state.guard().catalog.clone()
    }

    pub(crate) fn drop_sessions(&self) {
        self.idle_agents.guard().clear();
        self.consoles.guard().clear();
    }
}

/// A borrowed session. Dropping it without `release` discards the session.
pub(crate) struct Lease {
    session: Option<Box<dyn Session>>,
    home: Home,
}

enum Home {
    Pool(Arc<ConnRuntime>),
    Pinned(OwnedMutexGuard<Option<Box<dyn Session>>>),
}

impl Lease {
    pub(crate) fn session(&mut self) -> &mut Box<dyn Session> {
        #[expect(
            clippy::expect_used,
            reason = "the session is only taken by release or drop"
        )]
        self.session.as_mut().expect("lease holds a session")
    }

    /// Returns a clean session for reuse. Anything uncertain must be dropped instead.
    pub(crate) fn release(mut self) {
        let Some(session) = self.session.take() else {
            return;
        };
        match &mut self.home {
            Home::Pool(rt) => {
                let mut idle = rt.idle_agents.guard();
                if idle.len() < rt.max_idle {
                    idle.push(session);
                }
            }
            Home::Pinned(slot) => **slot = Some(session),
        }
    }
}

impl Service {
    pub(crate) fn runtime(&self, id: &ConnectionId) -> Result<Arc<ConnRuntime>, ServiceError> {
        if let Some(rt) = self.connections.await_free().get(id) {
            return Ok(Arc::clone(rt));
        }
        if self.setup.is_removed(id) {
            return Err(ServiceError::new(
                ErrorCode::TargetChanged,
                "This connection was removed. Copy the query to another connection to run it.",
            )
            .with_action(NextAction::CopyToCurrentRevision));
        }
        Err(crate::util::not_found("connection"))
    }

    pub(crate) fn all_runtimes(&self) -> Vec<Arc<ConnRuntime>> {
        let mut all: Vec<_> = self.connections.await_free().values().cloned().collect();
        all.sort_by_cached_key(|rt| (rt.name(), rt.id().clone()));
        all
    }

    pub(crate) async fn publish_connection(&self, rt: &ConnRuntime) {
        self.hub
            .broadcast(ServiceEvent::Connection {
                connection: rt.view(),
            })
            .await;
    }

    async fn open_db_session(
        &self,
        rt: &Arc<ConnRuntime>,
        role: SessionRole,
    ) -> Result<Box<dyn Session>, ServiceError> {
        if rt.state.guard().manually_disconnected {
            return Err(ServiceError::new(
                ErrorCode::Disconnected,
                format!("{} is disconnected.", rt.name()),
            )
            .with_action(NextAction::Reconnect));
        }
        if rt.is_retired() {
            return Err(rt.retired_error());
        }
        if let Some(missing) = rt.missing_secret() {
            return Err(missing);
        }
        let timeout = Duration::from_millis(self.limits.metadata.timeout_ms);
        let session = match tokio::time::timeout(
            timeout,
            self.connector
                .connect(&rt.seed.endpoint, &rt.seed.credentials, role),
        )
        .await
        {
            Ok(Ok(session)) => session,
            Ok(Err(error)) => return Err(error.into()),
            Err(_) => {
                return Err(ServiceError::new(
                    ErrorCode::ConnectionFailed,
                    format!("{} did not answer in time.", rt.name()),
                )
                .with_action(NextAction::Retry));
            }
        };
        // The connection may have been replaced while the server answered. A session opened for
        // the old configuration is discarded, never handed out.
        if rt.is_retired() {
            return Err(rt.retired_error());
        }
        self.check_identity(rt, session.identity().fingerprint.clone())
            .await?;
        rt.state.guard().capabilities = session.capabilities();
        Ok(session)
    }

    /// First contact records the fingerprint. Later contact must match it.
    async fn check_identity(
        &self,
        rt: &Arc<ConnRuntime>,
        fingerprint: String,
    ) -> Result<(), ServiceError> {
        let known = rt.expected_identity.guard().clone();
        let same = match known {
            Some(known) => known == fingerprint,
            None => {
                let (id, revision, seen) = (rt.id().clone(), rt.revision(), fingerprint.clone());
                let learned = self
                    .store
                    .call(move |db| db.learn_identity(&id, revision, &seen))
                    .await
                    .map_err(store_error)?;
                if !learned && rt.is_retired() {
                    return Err(rt.retired_error());
                }
                if learned {
                    // Only what is saved counts as known, so a failed write is tried again.
                    *rt.expected_identity.guard() = Some(fingerprint);
                }
                learned
            }
        };
        if !same {
            return Err(ServiceError::new(
                ErrorCode::IdentityMismatch,
                format!(
                    "{} is no longer the database Mirno connected to before. Execution is blocked.",
                    rt.name()
                ),
            )
            .with_action(NextAction::OpenConnectionSettings));
        }
        Ok(())
    }

    /// Checks out a session for a query. Console sessions are pinned per artifact; agent sessions
    /// come from a pool of clean idle sessions.
    pub(crate) async fn lease(
        &self,
        rt: &Arc<ConnRuntime>,
        role: SessionRole,
        pin: Option<&ArtifactId>,
    ) -> Result<Lease, ServiceError> {
        if rt.is_retired() {
            return Err(rt.retired_error());
        }
        if let (SessionRole::Console, Some(artifact)) = (role, pin) {
            let slot = {
                let mut consoles = rt.consoles.guard();
                consoles.entry(artifact.clone()).or_default().clone()
            };
            let mut guard = slot.lock_owned().await;
            let session = match guard.take() {
                Some(session) => session,
                None => self.open_db_session(rt, role).await?,
            };
            return Ok(Lease {
                session: Some(session),
                home: Home::Pinned(guard),
            });
        }
        let reused = rt.idle_agents.guard().pop();
        let session = match reused {
            Some(session) => session,
            None => self.open_db_session(rt, role).await?,
        };
        Ok(Lease {
            session: Some(session),
            home: Home::Pool(Arc::clone(rt)),
        })
    }

    pub(crate) async fn connect_runtime(&self, rt: &Arc<ConnRuntime>) -> Result<(), ServiceError> {
        {
            let mut state = rt.state.guard();
            state.manually_disconnected = false;
            state.status = ConnectionStatus::Connecting;
        }
        self.publish_connection(rt).await;
        match self.reload_catalog(rt).await {
            Ok(version) => {
                rt.state.guard().status = ConnectionStatus::Connected {
                    server_version: version,
                };
                self.publish_connection(rt).await;
                Ok(())
            }
            Err(error) => {
                rt.state.guard().status = ConnectionStatus::Failed {
                    error: error.clone(),
                };
                self.publish_connection(rt).await;
                Err(error)
            }
        }
    }

    /// Reads the catalog through the metadata session and returns the server version.
    async fn reload_catalog(&self, rt: &Arc<ConnRuntime>) -> Result<String, ServiceError> {
        let mut slot = rt.metadata.lock().await;
        let mut session = match slot.take() {
            Some(mut session) => match session.verify_identity().await {
                Ok(()) => session,
                Err(_) => self.open_db_session(rt, SessionRole::Metadata).await?,
            },
            None => self.open_db_session(rt, SessionRole::Metadata).await?,
        };
        rt.state.guard().status = ConnectionStatus::Indexing;
        self.publish_connection(rt).await;
        let version = session.identity().server_version.clone();
        let timeout = Duration::from_millis(self.limits.metadata.timeout_ms);
        let tables = tokio::time::timeout(timeout, session.catalog(timeout))
            .await
            .map_err(|_| {
                ServiceError::new(
                    ErrorCode::TimedOut,
                    "Reading the table definitions took too long.",
                )
                .with_action(NextAction::Retry)
            })?
            .map_err(ServiceError::from)?;
        let catalog = Catalog {
            target: rt.target(),
            indexed_at: stamp(self.clock.now()),
            tables: self.mark_restricted(rt, tables),
        };
        rt.state.guard().catalog = Some(catalog);
        *slot = Some(session);
        Ok(version)
    }

    fn mark_restricted(
        &self,
        rt: &ConnRuntime,
        mut tables: Vec<CatalogTable>,
    ) -> Vec<CatalogTable> {
        for table in &mut tables {
            let name = table.name.to_lowercase();
            for column in &mut table.columns {
                column.restricted = rt
                    .restricted
                    .contains(&(name.clone(), column.name.to_lowercase()));
            }
        }
        tables
    }

    /// The cached catalog, loaded on first use. Metadata work uses its own session.
    pub(crate) async fn catalog(
        &self,
        rt: &Arc<ConnRuntime>,
        refresh: bool,
    ) -> Result<Catalog, ServiceError> {
        if !refresh && let Some(catalog) = rt.cached_catalog() {
            return Ok(catalog);
        }
        let version = self.reload_catalog(rt).await.inspect_err(|error| {
            tracing::debug!(code = ?error.code, "catalog load failed");
        })?;
        {
            let mut state = rt.state.guard();
            if !matches!(state.status, ConnectionStatus::Connected { .. }) {
                state.status = ConnectionStatus::Connected {
                    server_version: version,
                };
            }
        }
        self.publish_connection(rt).await;
        rt.cached_catalog()
            .ok_or_else(|| internal("catalog", &"catalog missing after load"))
    }

    pub(crate) async fn disconnect_runtime(&self, rt: &Arc<ConnRuntime>) {
        {
            let mut state = rt.state.guard();
            state.manually_disconnected = true;
            state.status = ConnectionStatus::Disconnected;
        }
        *rt.metadata.lock().await = None;
        rt.drop_sessions();
        self.publish_connection(rt).await;
    }

    /// True when the relation is a view in the cached catalog.
    pub(crate) fn is_view(catalog: &Catalog, table: &str) -> bool {
        catalog
            .tables
            .iter()
            .any(|t| t.kind != RelationKind::Table && same_ignoring_case(&t.name, table))
    }
}

/// Sync read of an async-friendly lock. These locks are never held across an await.
pub(crate) trait ReadFree<T> {
    fn await_free(&self) -> std::sync::RwLockReadGuard<'_, T>;
}

impl<T> ReadFree<T> for std::sync::RwLock<T> {
    fn await_free(&self) -> std::sync::RwLockReadGuard<'_, T> {
        self.read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }
}
