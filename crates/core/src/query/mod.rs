//! The one query pipeline used by people, agents and MCP clients.
//!
//! [`prepare`] checks, [`run`] executes, and [`pages`] hands out the stored rows.

mod pages;
mod prepare;
mod run;

pub(crate) use pages::rows_gone;
pub(crate) use prepare::{Prepared, ReadRequest, denied_columns};
pub(crate) use run::{Launch, Terminal};

use crate::{
    Service,
    state::ActiveQuery,
    util::{Guard, invalid},
};
use mirno_contracts::{Actor, QueryId, ServiceError, ThreadId, defaults::QueryBudget};
use mirno_drivers::SessionRole;
use std::{
    collections::HashSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
};
use tokio::{
    sync::{Notify, watch},
    time::Instant,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CancelReason {
    User,
    Shutdown,
    Revoked,
    /// The connection was replaced or removed while the query ran.
    Reconfigured,
    /// The person disconnected while the query ran.
    Disconnected,
    NoListener,
    Stalled,
    Deadline,
}

/// The session role a statement of this actor runs in.
pub(crate) fn role_of(actor: &Actor) -> SessionRole {
    match actor {
        Actor::Person => SessionRole::Console,
        _ => SessionRole::AgentReader,
    }
}

/// A query the service can stop, from the moment it was accepted.
pub(crate) struct Registered {
    pub id: QueryId,
    pub cancel: watch::Receiver<Option<CancelReason>>,
    pub acks: Arc<AckTracker>,
}

/// Why a check made after a wait did not pass.
pub(crate) enum Recheck {
    /// The connection was replaced, removed or changed since the first checks.
    Outdated,
    Refused(ServiceError),
}

impl Service {
    /// What an actor's statements may use up.
    pub(crate) fn budget_for(&self, actor: &Actor) -> QueryBudget {
        match actor {
            Actor::Person => self.limits.manual,
            _ => self.limits.agent,
        }
    }

    /// Lets the service stop a query that was prepared for this actor. Stopping is also done at
    /// once when Mirno began closing in the meantime.
    pub(crate) fn register_query(
        &self,
        prepared: &Prepared,
        actor: &Actor,
        thread: Option<ThreadId>,
    ) -> Registered {
        let id = QueryId::generate();
        let (cancel_tx, cancel) = watch::channel(None);
        let acks = Arc::new(AckTracker::new());
        self.queries.add(
            id.clone(),
            ActiveQuery {
                connection: prepared.rt.id().clone(),
                revision: prepared.target.revision,
                cancel: cancel_tx,
                thread,
                session: actor.session_id().cloned(),
                grants: prepared.auth.grant_ids().to_vec(),
                acks: Arc::clone(&acks),
            },
        );
        self.stop_if_closing();
        Registered { id, cancel, acks }
    }

    /// What must still hold after a wait, before the engine is asked: the connection is the one
    /// the checks were made on, and the grants behind the read are alive. A person holds none.
    pub(crate) async fn recheck(&self, prepared: &Prepared, actor: &Actor) -> Result<(), Recheck> {
        if prepared.is_outdated() {
            return Err(Recheck::Outdated);
        }
        if !matches!(actor, Actor::Person) {
            self.grants_still_live(prepared.auth.grant_ids(), prepared.target.revision)
                .await
                .map_err(Recheck::Refused)?;
        }
        Ok(())
    }
}

/// Stops the query of a call nobody waits for any more. One that has ended is not touched.
pub(crate) struct StopWhenDropped<'a> {
    service: &'a Service,
    query: QueryId,
}

impl<'a> StopWhenDropped<'a> {
    pub(crate) fn new(service: &'a Service, query: QueryId) -> Self {
        Self { service, query }
    }
}

impl Drop for StopWhenDropped<'_> {
    fn drop(&mut self) {
        self.service.queries.stop(&self.query);
    }
}

/// Counts batches sent and acknowledged for one query.
pub(crate) struct AckTracker {
    sent: AtomicU32,
    acked: Mutex<HashSet<u32>>,
    notify: Notify,
}

impl AckTracker {
    pub(crate) fn new() -> Self {
        Self {
            sent: AtomicU32::new(0),
            acked: Mutex::new(HashSet::new()),
            notify: Notify::new(),
        }
    }

    fn unacknowledged(&self) -> usize {
        let acked = self.acked.guard().len();
        (self.sent.load(Ordering::SeqCst) as usize).saturating_sub(acked)
    }

    fn mark_sent(&self) {
        self.sent.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn acknowledge(&self, sequence: u32) -> Result<(), ServiceError> {
        if sequence >= self.sent.load(Ordering::SeqCst) {
            return Err(invalid("That batch has not been sent."));
        }
        self.acked.guard().insert(sequence);
        self.notify.notify_one();
        Ok(())
    }
}

/// Waits until then, or for ever.
pub(crate) async fn at(moment: Option<Instant>) {
    match moment {
        Some(moment) => tokio::time::sleep_until(moment).await,
        None => std::future::pending().await,
    }
}

pub(crate) async fn wait_cancel(rx: &mut watch::Receiver<Option<CancelReason>>) -> CancelReason {
    loop {
        if let Some(reason) = *rx.borrow_and_update() {
            return reason;
        }
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}
