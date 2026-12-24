//! The one owner of everything Mirno does. Windows, tools and the bridge all hold this.

mod confirm;
mod connections;
mod record;
mod start;

pub(crate) use record::{config_fingerprint, record_for, user_fingerprint};

use crate::{
    Clock, TrustedConfirmation,
    changes::ChangesState,
    config::Connector,
    events::Hub,
    help::HelpDesk,
    results::ResultStore,
    setup::SetupState,
    state::{
        ActiveQueries, Clients, Connections, GrantDeadlines, PendingAccess, PrivateValues,
        Providers, Turns,
    },
    util::store_error,
};
use mirno_contracts::{
    Actor, ErrorCode, ProjectId, RequestEnvelope, ResponseEnvelope, ServiceError, ServiceEvent,
    defaults::{Grants, Limits},
};
use mirno_store::{Db, Store, StoreError};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{mpsc, watch};

/// Bumped when classification or grant rules change in a way that must invalidate grants.
pub const POLICY_VERSION: u32 = 1;

pub(crate) const DATABASE_FILE: &str = "mirno.sqlite3";

pub struct Service {
    pub(crate) store: Store,
    pub(crate) clock: Arc<dyn Clock>,
    /// Projects in the order the host configured them.
    pub(crate) project_order: Vec<ProjectId>,
    pub(crate) agent_clock: Arc<dyn Clock>,
    pub(crate) grant_deadlines: GrantDeadlines,
    pub(crate) limits: Limits,
    pub(crate) grants: Grants,
    pub(crate) app_version: String,
    pub(crate) connector: Arc<dyn Connector>,
    pub(crate) confirmation: Arc<dyn TrustedConfirmation>,
    pub(crate) setup: SetupState,
    pub(crate) help: HelpDesk,
    pub(crate) hub: Hub,
    pub(crate) results: ResultStore,
    pub(crate) connections: Connections,
    pub(crate) clients: Clients,
    pub(crate) changes: ChangesState,
    pub(crate) providers: Providers,
    /// Held while a person picks the program of an agent.
    pub(crate) file_dialog: tokio::sync::Mutex<()>,
    pub(crate) queries: ActiveQueries,
    pub(crate) turns: Turns,
    pub(crate) pending_access: PendingAccess,
    pub(crate) private_values: PrivateValues,
    pub(crate) closing: AtomicBool,
    pub(crate) busy: watch::Sender<usize>,
}

/// Holds the service open until the work it guards has finished. See [`Service::begin_work`].
pub(crate) struct WorkGuard {
    busy: watch::Sender<usize>,
}

impl Drop for WorkGuard {
    fn drop(&mut self) {
        self.busy.send_modify(|n| *n = n.saturating_sub(1));
    }
}

impl Service {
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

    pub fn tool_host(self: &Arc<Self>, actor: Actor) -> Arc<dyn mirno_agents::ToolHost> {
        Arc::new(crate::tools::Host {
            service: Arc::clone(self),
            actor,
        })
    }

    /// Runs one piece of store work. A failure is logged in full and told to people without detail.
    pub(crate) async fn db<T, F>(&self, f: F) -> Result<T, ServiceError>
    where
        T: Send + 'static,
        F: FnOnce(&Db<'_>) -> Result<T, StoreError> + Send + 'static,
    {
        self.store.call(f).await.map_err(store_error)
    }

    fn stop_everything(&self) {
        self.turns.stop_all();
        self.queries.stop_all();
        self.pending_access.deny_all("Mirno is closing.");
    }

    /// Stops every turn and query, denies open access requests and closes the sessions.
    pub async fn shutdown(&self) {
        if self.closing.swap(true, Ordering::SeqCst) {
            return;
        }
        self.stop_everything();
        let mut rx = self.busy.subscribe();
        let limit = Duration::from_millis(self.limits.shutdown.work_ms);
        let _ = tokio::time::timeout(limit, async {
            self.close_clients().await;
            let _ = rx.wait_for(|n| *n == 0).await;
        })
        .await;
        for rt in self.connections.all() {
            rt.drop_sessions();
            *rt.metadata.lock().await = None;
        }
        self.hub.close_all();
        tracing::info!("service stopped");
    }

    /// Accepts work that outlives its request, or refuses it because Mirno is closing. The work
    /// is counted before closing is looked at, so `shutdown` waits for all that was accepted.
    ///
    /// Work that can be stopped only later has to look once more when that is so, because
    /// `shutdown` stops what it knows of once. See [`Self::stop_if_closing`].
    pub(crate) fn begin_work(&self) -> Result<WorkGuard, ServiceError> {
        self.busy.send_modify(|n| *n += 1);
        let guard = WorkGuard {
            busy: self.busy.clone(),
        };
        self.ensure_open()?;
        Ok(guard)
    }

    /// Called when a query was registered, for a `shutdown` that began before that.
    pub(crate) fn stop_if_closing(&self) {
        if self.closing.load(Ordering::SeqCst) {
            self.queries.stop_all();
        }
    }

    pub(crate) fn ensure_open(&self) -> Result<(), ServiceError> {
        if self.closing.load(Ordering::SeqCst) {
            Err(ServiceError::new(ErrorCode::Busy, "Mirno is closing."))
        } else {
            Ok(())
        }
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
