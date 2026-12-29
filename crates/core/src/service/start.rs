//! From a configuration to a running service.

use super::{DATABASE_FILE, config_fingerprint, record_for, user_fingerprint};
use crate::{
    ConnectionSeed, Service, ServiceConfig, ServiceOptions,
    changes::ChangesState,
    events::Hub,
    help::HelpDesk,
    results::{Overhead, ResultStore},
    runtime::{ConnRuntime, UserMeta},
    setup::{SetupState, logins},
    state::{
        ActiveQueries, Clients, Connections, GrantDeadlines, PendingAccess, PrivateValues,
        Providers, Turns,
    },
    util::{broken_off, internal, stamp, store_error},
};
use mirno_contracts::{
    ConnectionId, ErrorCode, Project, ProjectId, Provider, ProviderStatus, ServiceError,
};
use mirno_store::{
    ConnectionRecord, ConnectionUpsert, EachSecret, SecretStore, Store, StoreError,
    UserConnectionRecord,
};
use std::{
    collections::HashSet,
    path::Path,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::Duration,
};
use tokio::sync::watch;

async fn open_store(data_dir: &Path, secrets: Arc<dyn SecretStore>) -> Result<Store, ServiceError> {
    std::fs::create_dir_all(data_dir).map_err(|e| internal("data directory", &e))?;
    let path = data_dir.join(DATABASE_FILE);
    tokio::task::spawn_blocking(move || Store::open(&path, secrets.as_ref()))
        .await
        .map_err(|e| broken_off("open store", &e))?
        .map_err(|e| match e {
            StoreError::NewerSchema { .. } => ServiceError::new(ErrorCode::Conflict, e.to_string()),
            other => internal("open store", &other),
        })
}

/// Ends every grant of the last run, then stores the projects and connections the host brought.
async fn store_samples(
    store: &Store,
    projects: Vec<Project>,
    seeds: Vec<ConnectionSeed>,
    now: String,
) -> Result<Vec<ConnectionUpsert>, ServiceError> {
    store
        .call(move |db| {
            db.revoke_all_grants(&now)?;
            for project in &projects {
                db.upsert_project(project)?;
            }
            seeds
                .iter()
                .map(|seed| db.upsert_connection(&record_for(seed, &config_fingerprint(seed))))
                .collect::<Result<Vec<_>, _>>()
        })
        .await
        .map_err(store_error)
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
            help,
            setup,
            gateway,
        } = config;
        let store = open_store(&data_dir, Arc::clone(&setup.secrets)).await?;

        let project_order: Vec<ProjectId> = projects.iter().map(|p| p.id.clone()).collect();
        let sample_ids: HashSet<ConnectionId> = connections
            .iter()
            .map(|c| c.connection_id.clone())
            .collect();
        let started = stamp(clock.now());
        let upserts = store_samples(&store, projects, connections.clone(), started).await?;
        let removed = store
            .call(|db| db.removed_connection_ids())
            .await
            .map_err(store_error)?;
        let setup_state = SetupState::new(
            setup,
            options.host_keys,
            options.setup,
            removed.iter().cloned().collect(),
            std::fs::canonicalize(&data_dir).unwrap_or_else(|_| data_dir.clone()),
            sample_ids,
        );
        let (busy, _) = watch::channel(0usize);
        let service = Arc::new(Self {
            store,
            clock,
            agent_clock,
            project_order,
            grant_deadlines: GrantDeadlines::default(),
            hub: Hub::new(
                Duration::from_millis(options.limits.batch.acknowledge_timeout_ms),
                options.limits.events_per_window_max,
            ),
            results: ResultStore::new(
                options.limits.result_store_bytes,
                options.pairing.result_store_bytes,
                options.limits.result_handles_max,
                Overhead {
                    page: options.limits.result_page_overhead_bytes,
                    row: options.limits.result_row_overhead_bytes,
                },
            ),
            limits: options.limits,
            grants: options.grants,
            app_version,
            connector: options.connector,
            confirmation,
            setup: setup_state,
            help: HelpDesk {
                host: help,
                help: options.help,
                repository: options.repository,
            },
            connections: Connections::default(),
            clients: Clients::new(gateway, options.pairing),
            changes: ChangesState::new(options.changes),
            providers: Providers::new(providers),
            file_dialog: tokio::sync::Mutex::default(),
            queries: ActiveQueries::default(),
            turns: Turns::default(),
            pending_access: PendingAccess::default(),
            private_values: PrivateValues::default(),
            closing: AtomicBool::new(false),
            busy,
        });

        let now = stamp(service.clock.now());
        for (seed, upsert) in connections.into_iter().zip(upserts) {
            service.install_stored(seed, upsert, None, &now).await?;
        }
        service.load_user_connections(&now).await?;
        service.sweep_sample_file().await;
        service.sweep_removed_connections(removed);
        service.close_changes_of_last_run().await?;
        service.load_clients().await?;
        service.load_agent_programs().await?;
        service.providers.refresh_unknown().await;
        service.look_for_providers();
        service.watch_unused_sessions();
        service.watch_ways_back();
        tracing::info!(version = %service.app_version, "service started");
        Ok(service)
    }

    /// Starts the connections people added, with their secrets read from the credential store.
    async fn load_user_connections(self: &Arc<Self>, now: &str) -> Result<(), ServiceError> {
        let rows = self.db(|db| db.list_user_connections()).await?;
        for (record, user) in rows {
            self.load_user_connection(record, user, now).await?;
        }
        Ok(())
    }

    /// One that this build cannot open is left out with a warning, so the rest still start.
    async fn load_user_connection(
        self: &Arc<Self>,
        record: ConnectionRecord,
        user: UserConnectionRecord,
        now: &str,
    ) -> Result<(), ServiceError> {
        let endpoint = crate::setup::to_endpoint(&user.endpoint);
        if self.setup.sample_ids.contains(&record.id) {
            tracing::warn!("a stored connection has the id of a sample connection and was skipped");
            return Ok(());
        }
        self.sweep_secrets(&record.id, &user.homes).await;
        if let Err(reason) = self.setup.config.endpoints.permit(&endpoint) {
            tracing::warn!(
                reason = reason.0,
                "a stored connection is not allowed in this build and was skipped"
            );
            return Ok(());
        }
        let held = self
            .load_secrets(&record.id, &user.homes, &user.endpoint)
            .await;
        let (credentials, change_login) = logins(
            &user.endpoint,
            EachSecret::from_fn(|kind| held.get(kind).value.clone()),
        );
        let seed = ConnectionSeed {
            connection_id: record.id,
            project_id: record.project_id,
            name: record.name,
            environment: record.environment,
            dialect: record.dialect,
            endpoint,
            credentials,
            change_login,
            endpoint_label: crate::setup::endpoint_label(&user.endpoint),
            database: record.database,
            schema: record.schema,
            snapshot_at: None,
            restricted_columns: record.restricted_columns,
            agent_reads: record.agent_reads,
        };
        let fresh = record_for(
            &seed,
            &user_fingerprint(&seed, user.epoch, user.follows_replaced),
        );
        // The address comes from the store, so it is the one the identity was learned at.
        let upsert = self
            .db(move |db| db.upsert_connection_keeping(&fresh, true))
            .await?;
        let meta = UserMeta {
            endpoint: user.endpoint,
            epoch: user.epoch,
            secrets: EachSecret::from_fn(|kind| held.get(kind).state),
            homes: user.homes,
            server: Arc::new(Mutex::new(user.server)),
            follows_replaced: user.follows_replaced,
        };
        self.install_stored(seed, upsert, Some(meta), now).await
    }

    /// Puts a connection to use as it was just stored. Grants of an older revision end.
    async fn install_stored(
        &self,
        seed: ConnectionSeed,
        upsert: ConnectionUpsert,
        user: Option<UserMeta>,
        now: &str,
    ) -> Result<(), ServiceError> {
        let id = upsert.record.id.clone();
        let revision = upsert.record.revision;
        let mut rt = ConnRuntime::new(
            seed,
            upsert.record,
            self.limits.concurrent_queries_per_target,
        );
        if let Some(meta) = user {
            rt = rt.with_user(meta);
        }
        self.connections.install(Arc::new(rt));
        if upsert.revision_bumped {
            self.revoke_stale(&id, revision, now).await?;
        }
        Ok(())
    }

    /// Looking for programs can take seconds, so the app opens before it is done.
    fn look_for_providers(self: &Arc<Self>) {
        let unfinished = |p: &Provider| p.status == ProviderStatus::Checking;
        if !self.providers.list().iter().any(unfinished) {
            return;
        }
        let service = Arc::clone(self);
        tokio::spawn(async move {
            service.providers.refresh().await;
            service.publish_providers().await;
        });
    }

    /// Closes tab sessions that were left alone, also when no other query runs. Ends with the
    /// service.
    fn watch_unused_sessions(self: &Arc<Self>) {
        let service = Arc::downgrade(self);
        let pause = Duration::from_millis(
            (self.limits.sessions.console_idle_ms / 2).max(self.limits.sessions.sweep_min_ms),
        );
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(pause).await;
                let Some(service) = service.upgrade() else {
                    return;
                };
                for rt in service.connections.all() {
                    rt.close_unused_consoles(&service.limits.sessions);
                }
            }
        });
    }
}
