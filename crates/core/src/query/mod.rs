//! The one query pipeline used by people, agents and MCP clients.
//!
//! [`prepare`] checks, [`run`] executes, and [`pages`] hands out the stored rows.

mod pages;
mod prepare;
mod run;

pub(crate) use prepare::{Prepared, ReadRequest};
pub(crate) use run::{Launch, Terminal};

use crate::{
    Service,
    util::{Guard, invalid},
};
use mirno_contracts::{QueryId, ServiceError};
use std::{
    collections::HashSet,
    sync::{
        Mutex,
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
