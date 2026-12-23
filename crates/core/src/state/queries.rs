use crate::{
    query::{AckTracker, CancelReason},
    util::Guard,
};
use mirno_contracts::{ClientSessionId, ConnectionId, GrantId, QueryId, ServiceError, ThreadId};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::watch;

pub(crate) struct ActiveQuery {
    pub connection: ConnectionId,
    pub revision: u32,
    pub cancel: watch::Sender<Option<CancelReason>>,
    pub thread: Option<ThreadId>,
    /// The connection of a paired program that started it.
    pub session: Option<ClientSessionId>,
    pub grants: Vec<GrantId>,
    pub acks: Arc<AckTracker>,
}

/// Everything that runs or is planned on a database now.
#[derive(Default)]
pub(crate) struct ActiveQueries {
    map: Mutex<HashMap<QueryId, ActiveQuery>>,
}

impl ActiveQueries {
    pub(crate) fn add(&self, id: QueryId, query: ActiveQuery) {
        self.map.guard().insert(id, query);
    }

    pub(crate) fn remove(&self, id: &QueryId) {
        self.map.guard().remove(id);
    }

    fn stop_where(&self, reason: CancelReason, wanted: impl Fn(&ActiveQuery) -> bool) {
        for query in self.map.guard().values().filter(|query| wanted(query)) {
            let _ = query.cancel.send(Some(reason));
        }
    }

    pub(crate) fn stop(&self, id: &QueryId) {
        if let Some(query) = self.map.guard().get(id) {
            let _ = query.cancel.send(Some(CancelReason::User));
        }
    }

    pub(crate) fn stop_under(&self, grant: &GrantId) {
        self.stop_where(CancelReason::Revoked, |query| query.grants.contains(grant));
    }

    /// Stops every query that was accepted for this revision of the connection.
    pub(crate) fn stop_on(&self, connection: &ConnectionId, revision: u32, reason: CancelReason) {
        self.stop_where(reason, |query| {
            query.connection == *connection && query.revision == revision
        });
    }

    pub(crate) fn stop_for_thread(&self, thread: &ThreadId) {
        self.stop_where(CancelReason::User, |query| {
            query.thread.as_ref() == Some(thread)
        });
    }

    pub(crate) fn stop_for_session(&self, session: &ClientSessionId) {
        self.stop_where(CancelReason::User, |query| {
            query.session.as_ref() == Some(session)
        });
    }

    pub(crate) fn stop_all(&self) {
        self.stop_where(CancelReason::Shutdown, |_| true);
    }

    /// A query that has ended needs no acknowledgement any more.
    pub(crate) fn acknowledge(&self, id: &QueryId, sequence: u32) -> Result<(), ServiceError> {
        let acks = self.map.guard().get(id).map(|q| Arc::clone(&q.acks));
        acks.map_or(Ok(()), |acks| acks.acknowledge(sequence))
    }
}
