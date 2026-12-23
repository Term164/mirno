use super::Asking;
use crate::util::Guard;
use mirno_contracts::{Actor, ClientId, ClientSessionId, defaults::Pairing};
use mirno_link::{Gateway, Standing};
use mirno_store::ClientRecord;
use std::{
    collections::{BTreeMap, HashMap},
    sync::{Arc, Mutex},
};

/// One connection of a paired program. It starts without any access.
pub(crate) struct PairedSession {
    pub id: ClientSessionId,
    pub client: ClientRecord,
    pub asking: Asking,
}

impl PairedSession {
    pub(crate) fn actor(&self) -> Actor {
        Actor::ExternalClient {
            client_id: self.client.id.clone(),
            session_id: self.id.clone(),
            name: self.client.name.clone(),
        }
    }
}

struct Paired {
    record: ClientRecord,
    /// What lets the program in. `None` when Mirno has no link, or while it is removed.
    standing: Option<Standing>,
}

/// The programs a person paired, and their connections.
pub(crate) struct Clients {
    pub gateway: Arc<Gateway>,
    pub limits: Pairing,
    /// Changes to the list run one at a time.
    pub lock: tokio::sync::Mutex<()>,
    /// Held while a person is asked whether to pair a program.
    pub asking: tokio::sync::Mutex<()>,
    paired: Mutex<BTreeMap<ClientId, Paired>>,
    sessions: Mutex<HashMap<ClientSessionId, Arc<PairedSession>>>,
}

impl Clients {
    pub(crate) fn new(gateway: Arc<Gateway>, limits: Pairing) -> Self {
        Self {
            gateway,
            limits,
            lock: tokio::sync::Mutex::default(),
            asking: tokio::sync::Mutex::default(),
            paired: Mutex::default(),
            sessions: Mutex::default(),
        }
    }

    pub(crate) fn add(&self, record: ClientRecord, standing: Option<Standing>) {
        self.paired
            .guard()
            .insert(record.id.clone(), Paired { record, standing });
    }

    /// Oldest first.
    pub(crate) fn list(&self) -> Vec<ClientRecord> {
        let paired = self.paired.guard();
        paired
            .values()
            .map(|paired| paired.record.clone())
            .collect()
    }

    pub(crate) fn get(&self, id: &ClientId) -> Option<ClientRecord> {
        self.paired
            .guard()
            .get(id)
            .map(|paired| paired.record.clone())
    }

    /// Takes what lets the program in, to end it.
    pub(crate) fn take_standing(&self, id: &ClientId) -> Option<Standing> {
        self.paired.guard().get_mut(id)?.standing.take()
    }

    pub(crate) fn forget(&self, id: &ClientId) {
        self.paired.guard().remove(id);
    }

    pub(crate) fn begin_session(&self, client: ClientRecord) -> Arc<PairedSession> {
        let session = Arc::new(PairedSession {
            id: ClientSessionId::generate(),
            client,
            asking: Asking::default(),
        });
        self.sessions
            .guard()
            .insert(session.id.clone(), Arc::clone(&session));
        session
    }

    pub(crate) fn end_session(&self, id: &ClientSessionId) -> Option<Arc<PairedSession>> {
        self.sessions.guard().remove(id)
    }

    pub(crate) fn session(&self, id: &ClientSessionId) -> Option<Arc<PairedSession>> {
        self.sessions.guard().get(id).cloned()
    }

    pub(crate) fn sessions_of(&self, id: &ClientId) -> usize {
        let sessions = self.sessions.guard();
        sessions.values().filter(|s| s.client.id == *id).count()
    }
}
