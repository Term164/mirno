use crate::{
    Clock, ConnectionSeed, ServiceConfig, ServiceOptions, TrustedConfirmation,
    access::PendingAccess,
    config::Connector,
    events::Hub,
    query::ActiveQuery,
    results::ResultStore,
    runtime::ConnRuntime,
    turns::TurnCtx,
    util::{internal, stamp, store_error},
};
use mirno_agents::AgentProvider;
use mirno_contracts::{
    AccessRequestId, Actor, ArtifactId, ConnectionId, ErrorCode, GrantId, ProjectId, Provider,
    QueryId, QueryParam, RequestEnvelope, ResponseEnvelope, ServiceError, ServiceEvent, ThreadId,
    defaults::{Grants, Limits},
};
use mirno_store::{AuditEvent, ConnectionRecord, Store};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, RwLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{mpsc, watch};

/// Bumped when classification or grant rules change in a way that must invalidate grants.
pub const POLICY_VERSION: u32 = 1;

const DATABASE_FILE: &str = "mirno.sqlite3";

/// An artifact's draft (`None`) or one of its versions.
pub(crate) type EphemeralKey = (ArtifactId, Option<u32>);

pub struct Service {
    pub(crate) store: Store,
    pub(crate) clock: Arc<dyn Clock>,
    /// Projects in the order the host configured them.
    pub(crate) project_order: Vec<ProjectId>,
    pub(crate) agent_clock: Arc<dyn Clock>,
    /// Monotonic end of every grant made in this run. A grant without an entry has ended, and
    /// setting the wall clock back never extends one.
    pub(crate) grant_deadlines: Mutex<HashMap<GrantId, tokio::time::Instant>>,
    pub(crate) limits: Limits,
    pub(crate) grants: Grants,
    pub(crate) app_version: String,
    pub(crate) connector: Arc<dyn Connector>,
    pub(crate) confirmation: Arc<dyn TrustedConfirmation>,
    pub(crate) hub: Hub,
    pub(crate) results: ResultStore,
    pub(crate) connections: RwLock<HashMap<ConnectionId, Arc<ConnRuntime>>>,
    pub(crate) providers: Vec<Arc<dyn AgentProvider>>,
    pub(crate) provider_info: RwLock<Vec<Provider>>,
    pub(crate) queries: Mutex<HashMap<QueryId, ActiveQuery>>,
    pub(crate) turns: Mutex<HashMap<ThreadId, Arc<TurnCtx>>>,
    pub(crate) pending_access: Mutex<HashMap<AccessRequestId, PendingAccess>>,
    /// Bound values on production-like targets live here for the life of the process only.
    pub(crate) ephemeral: Mutex<HashMap<EphemeralKey, Vec<QueryParam>>>,
    pub(crate) closing: AtomicBool,
    pub(crate) busy: watch::Sender<usize>,
}

/// Holds the service open until the work it guards has finished.
pub(crate) struct WorkGuard {
    busy: watch::Sender<usize>,
}

impl WorkGuard {
    pub(crate) fn new(service: &Service) -> Self {
        service.busy.send_modify(|n| *n += 1);
        Self {
            busy: service.busy.clone(),
        }
    }
}

impl Drop for WorkGuard {
    fn drop(&mut self) {
        self.busy.send_modify(|n| *n = n.saturating_sub(1));
    }
}

pub(crate) fn config_fingerprint(seed: &ConnectionSeed) -> String {
    let mut restricted: Vec<String> = seed
        .restricted_columns
        .iter()
        .map(|(t, c)| format!("{}.{}", t.to_lowercase(), c.to_lowercase()))
        .collect();
    restricted.sort();
    format!(
        "{:?}|{:?}|{:?}|{}|{:?}|{}",
        seed.endpoint,
        seed.environment,
        seed.dialect,
        seed.database,
        seed.schema,
        restricted.join(",")
    )
}

fn record_for(seed: &ConnectionSeed) -> ConnectionRecord {
    ConnectionRecord {
        id: seed.connection_id.clone(),
        project_id: seed.project_id.clone(),
        name: seed.name.clone(),
        environment: seed.environment,
        dialect: seed.dialect,
        revision: 0,
        policy_version: POLICY_VERSION,
        identity_fingerprint: None,
        config_fingerprint: config_fingerprint(seed),
        endpoint_label: seed.endpoint_label.clone(),
        database: seed.database.clone(),
        schema: seed.schema.clone(),
        snapshot_at: seed.snapshot_at.clone(),
        restricted_columns: seed.restricted_columns.clone(),
    }
}

impl Service {
    pub async fn start(config: ServiceConfig) -> Result<Arc<Self>, ServiceError> {
        Self::start_with(config, ServiceOptions::standard()).await
    }

    pub async fn start_with(
        config: ServiceConfig,
        options: ServiceOptions,
    ) -> Result<Arc<Self>, ServiceError> {
        let ServiceConfig {
            data_dir,
            app_version,
            clock,
            agent_clock,
            projects,
            connections,
            providers,
            confirmation,
        } = config;
        std::fs::create_dir_all(&data_dir).map_err(|e| internal("data directory", &e))?;
        let path = data_dir.join(DATABASE_FILE);
        let store = tokio::task::spawn_blocking(move || Store::open(&path))
            .await
            .map_err(|e| internal("open store", &e))?
            .map_err(|e| match e {
                mirno_store::StoreError::NewerSchema { .. } => {
                    ServiceError::new(ErrorCode::Conflict, e.to_string())
                }
                other => internal("open store", &other),
            })?;

        let project_order: Vec<ProjectId> = projects.iter().map(|p| p.id.clone()).collect();
        let seeds = connections.clone();
        let started = stamp(clock.now());
        let upserts = store
            .call(move |db| {
                db.revoke_all_grants(&started)?;
                for project in &projects {
                    db.upsert_project(project)?;
                }
                seeds
                    .iter()
                    .map(|seed| db.upsert_connection(&record_for(seed)))
                    .collect::<Result<Vec<_>, _>>()
            })
            .await
            .map_err(store_error)?;

        let (busy, _) = watch::channel(0usize);
        let service = Arc::new(Self {
            store,
            clock,
            agent_clock,
            project_order,
            grant_deadlines: Mutex::new(HashMap::new()),
            hub: Hub::new(Duration::from_millis(
                options.limits.batch.acknowledge_timeout_ms,
            )),
            results: ResultStore::new(options.limits.result_store_bytes),
            limits: options.limits,
            grants: options.grants,
            app_version,
            connector: options.connector,
            confirmation,
            connections: RwLock::new(HashMap::new()),
            providers,
            provider_info: RwLock::new(Vec::new()),
            queries: Mutex::new(HashMap::new()),
            turns: Mutex::new(HashMap::new()),
            pending_access: Mutex::new(HashMap::new()),
            ephemeral: Mutex::new(HashMap::new()),
            closing: AtomicBool::new(false),
            busy,
        });

        let now = stamp(service.clock.now());
        for (seed, upsert) in connections.into_iter().zip(upserts) {
            let id = upsert.record.id.clone();
            let revision = upsert.record.revision;
            let rt = Arc::new(ConnRuntime::new(
                seed,
                upsert.record,
                service.limits.concurrent_queries_per_target,
            ));
            service
                .connections
                .write()
                .map_err(|_| internal("connections", &"lock poisoned"))?
                .insert(id.clone(), rt);
            if upsert.revision_bumped {
                service.revoke_stale(&id, revision, &now).await?;
            }
        }
        service.refresh_providers().await;
        tracing::info!(version = %service.app_version, "service started");
        Ok(service)
    }

    /// Opens a window-facing session. The receiver gets every event the service publishes.
    pub fn open_session(self: &Arc<Self>) -> (ClientSession, mpsc::Receiver<ServiceEvent>) {
        let rx = self.hub.subscribe();
        (
            ClientSession {
                service: Arc::clone(self),
            },
            rx,
        )
    }

    /// Replaces one connection's configuration. A changed endpoint, environment or restricted
    /// column set moves the revision on and invalidates its grants.
    pub async fn update_connection(
        self: &Arc<Self>,
        seed: ConnectionSeed,
    ) -> Result<(), ServiceError> {
        let record = record_for(&seed);
        let upsert = self
            .store
            .call(move |db| db.upsert_connection(&record))
            .await
            .map_err(store_error)?;
        let id = upsert.record.id.clone();
        let old = self
            .connections
            .read()
            .ok()
            .and_then(|m| m.get(&id).cloned());
        let rt = Arc::new(ConnRuntime::new(
            seed,
            upsert.record,
            self.limits.concurrent_queries_per_target,
        ));
        self.connections
            .write()
            .map_err(|_| internal("connections", &"lock poisoned"))?
            .insert(id.clone(), Arc::clone(&rt));
        if let Some(old) = old {
            old.drop_sessions();
        }
        if upsert.revision_bumped {
            let now = stamp(self.clock.now());
            self.revoke_stale(&id, rt.revision(), &now).await?;
        }
        self.publish_connection(&rt).await;
        Ok(())
    }

    pub(crate) async fn revoke_stale(
        &self,
        connection: &ConnectionId,
        current: u32,
        now: &str,
    ) -> Result<(), ServiceError> {
        let (connection_id, at) = (connection.clone(), now.to_owned());
        let revoked = self
            .store
            .call(move |db| db.revoke_stale_grants(&connection_id, current, &at))
            .await
            .map_err(store_error)?;
        for grant in revoked {
            self.cancel_queries_under(&grant.id);
            self.hub.broadcast(ServiceEvent::Grant { grant }).await;
        }
        Ok(())
    }

    /// The redacted audit trail, oldest first.
    pub async fn audit_events(&self) -> Result<Vec<AuditEvent>, ServiceError> {
        self.store
            .call(|db| db.list_audit())
            .await
            .map_err(store_error)
    }

    pub fn tool_host(self: &Arc<Self>, actor: Actor) -> Arc<dyn mirno_agents::ToolHost> {
        Arc::new(crate::tools::Host {
            service: Arc::clone(self),
            actor,
        })
    }

    /// Stops every turn and query, denies open access requests and closes the sessions.
    pub async fn shutdown(&self) {
        if self.closing.swap(true, Ordering::SeqCst) {
            return;
        }
        self.stop_everything();
        let mut rx = self.busy.subscribe();
        let limit = Duration::from_millis(self.limits.metadata.timeout_ms.saturating_mul(2));
        let _ = tokio::time::timeout(limit, rx.wait_for(|n| *n == 0)).await;
        for provider in &self.providers {
            provider.shutdown().await;
        }
        for rt in self.all_runtimes() {
            rt.drop_sessions();
            *rt.metadata.lock().await = None;
        }
        self.hub.close_all();
        tracing::info!("service stopped");
    }

    pub(crate) fn ensure_open(&self) -> Result<(), ServiceError> {
        if self.closing.load(Ordering::SeqCst) {
            Err(ServiceError::new(ErrorCode::Busy, "Mirno is closing."))
        } else {
            Ok(())
        }
    }

    /// How long a record waits for memory: as long as the longest query may hold it.
    pub(crate) fn record_patience(&self) -> Duration {
        Duration::from_millis(
            self.limits
                .manual
                .timeout_ms
                .max(self.limits.agent.timeout_ms),
        )
    }

    pub(crate) async fn audit(&self, event: AuditEvent) {
        let stored = self
            .store
            .call_patiently(self.record_patience(), move |db| db.insert_audit(&event))
            .await;
        if let Err(error) = stored {
            tracing::error!(error = %error, "audit event could not be stored");
        }
    }

    #[expect(clippy::too_many_arguments, reason = "one flat redacted record")]
    pub(crate) fn audit_event(
        &self,
        kind: &str,
        actor: &Actor,
        rt: Option<&ConnRuntime>,
        request_id: &str,
        authorization: &str,
        elapsed_ms: u32,
        rows: Option<u32>,
        outcome: &str,
    ) -> AuditEvent {
        AuditEvent {
            id: format!("aud_{}", uuid::Uuid::now_v7().simple()),
            at: stamp(self.clock.now()),
            kind: kind.to_owned(),
            actor: actor.clone(),
            project_id: rt.map(|r| r.seed.project_id.clone()),
            connection_id: rt.map(|r| r.id().clone()),
            revision: rt.map(ConnRuntime::revision),
            request_id: request_id.to_owned(),
            authorization: authorization.to_owned(),
            elapsed_ms,
            rows,
            outcome: outcome.to_owned(),
        }
    }

    pub(crate) async fn refresh_providers(&self) {
        let mut found = Vec::with_capacity(self.providers.len());
        for provider in &self.providers {
            found.push(provider.discover().await);
        }
        if let Ok(mut info) = self.provider_info.write() {
            *info = found;
        }
    }

    pub(crate) fn provider_infos(&self) -> Vec<Provider> {
        self.provider_info
            .read()
            .map(|p| p.clone())
            .unwrap_or_default()
    }
}

/// A window's handle on the service. Every request is made as the person at the keyboard.
#[derive(Clone)]
pub struct ClientSession {
    service: Arc<Service>,
}

impl ClientSession {
    pub async fn handle(&self, envelope: RequestEnvelope) -> ResponseEnvelope {
        let request_id = envelope.request_id.clone();
        let result = match envelope.check_protocol() {
            Err(error) => Err(error),
            Ok(()) => self.service.dispatch(&request_id, envelope.request).await,
        };
        ResponseEnvelope::from_result(request_id, result)
    }
}
