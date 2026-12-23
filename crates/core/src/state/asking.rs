use crate::access::Wanted;
use mirno_contracts::{ConnectionId, GrantAction, ServiceError, TableRef};
use std::sync::Arc;
use tokio::{sync::watch, time::Instant};

/// What somebody needs who can ask a person for access: an agent's turn, or one connection of a
/// paired program.
#[derive(Default)]
pub(crate) struct Asking {
    stop: watch::Sender<bool>,
    /// Held while a person is asked. Keeps the last answer when it was a no.
    pub refusal: Arc<tokio::sync::Mutex<Option<Refusal>>>,
}

impl Asking {
    /// Ends an open question, and allows no further one.
    pub(crate) fn stop(&self) {
        self.stop.send_replace(true);
    }

    pub(crate) fn stopped(&self) -> bool {
        *self.stop.borrow()
    }

    /// Turns true when this is stopped.
    pub(crate) fn watch(&self) -> watch::Receiver<bool> {
        self.stop.subscribe()
    }
}

/// A no to a question. It also answers the same question asked while it was open.
pub(crate) struct Refusal {
    at: Instant,
    connection: ConnectionId,
    actions: Vec<GrantAction>,
    tables: Vec<TableRef>,
    pub error: ServiceError,
}

impl Refusal {
    pub(crate) fn new(wanted: Wanted<'_>, error: ServiceError) -> Self {
        Self {
            at: Instant::now(),
            connection: wanted.rt.id().clone(),
            actions: wanted.actions.to_vec(),
            tables: wanted.tables.to_vec(),
            error,
        }
    }

    /// Whether it answers a call that has waited `since` then.
    pub(crate) fn answers(&self, wanted: Wanted<'_>, since: Instant) -> bool {
        self.at >= since
            && self.connection == *wanted.rt.id()
            && self.actions == wanted.actions
            && self.tables == wanted.tables
    }
}
