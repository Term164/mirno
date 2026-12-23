use super::{Asking, Refusals, Serial, Views};
use crate::util::Guard;
use chrono::{DateTime, TimeDelta, Utc};
use mirno_contracts::{
    AccessRequest, Actor, ClientId, ClientSessionId, ErrorCode, ServiceError, defaults::Pairing,
};
use mirno_link::{Gateway, Standing};
use mirno_store::ClientRecord;
use std::{
    collections::{BTreeMap, HashMap, VecDeque},
    sync::{Arc, Mutex},
};

/// One connection of a paired program. It starts without any access.
pub(crate) struct PairedSession {
    pub id: ClientSessionId,
    pub client: ClientRecord,
    pub asking: Asking,
    pub views: Views,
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
    changing: tokio::sync::Mutex<()>,
    /// Held while a person is asked whether to pair a program.
    pairing: tokio::sync::Mutex<()>,
    paired: Mutex<BTreeMap<ClientId, Paired>>,
    sessions: Mutex<HashMap<ClientSessionId, Arc<PairedSession>>>,
    refusals: Mutex<HashMap<ClientId, Refusals>>,
    /// When each program brought the window forward, the oldest first.
    openings: Mutex<HashMap<ClientId, VecDeque<DateTime<Utc>>>>,
}

impl Clients {
    pub(crate) fn new(gateway: Arc<Gateway>, limits: Pairing) -> Self {
        Self {
            gateway,
            limits,
            changing: tokio::sync::Mutex::default(),
            pairing: tokio::sync::Mutex::default(),
            paired: Mutex::default(),
            sessions: Mutex::default(),
            refusals: Mutex::default(),
            openings: Mutex::default(),
        }
    }

    /// Waits until no other change of the list is running.
    pub(crate) async fn change_list(&self) -> Serial<'_> {
        Serial::wait_for(&self.changing).await
    }

    /// Starts asking a person whether to pair a program. Busy while another question is open.
    pub(crate) fn begin_pairing(&self) -> Result<Serial<'_>, ServiceError> {
        Serial::try_take(&self.pairing).ok_or_else(|| {
            ServiceError::new(
                ErrorCode::Busy,
                "Answer the open question about pairing first.",
            )
        })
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
        self.refusals.guard().remove(id);
        self.openings.guard().remove(id);
    }

    /// Remembers how a question to a program ended. A yes ends what earlier noes stood for.
    pub(crate) fn answered(
        &self,
        request: &AccessRequest,
        no: Option<ServiceError>,
        now: DateTime<Utc>,
    ) {
        let Some(client_id) = request.actor.client_id() else {
            return;
        };
        let mut refusals = self.refusals.guard();
        match no {
            None => {
                refusals.remove(client_id);
            }
            Some(told) => {
                let of_client = refusals.entry(client_id.clone()).or_default();
                of_client.add(request, told, now, &self.limits);
            }
        }
    }

    /// The answer when a person said no to this a short while ago.
    pub(crate) fn refusal(
        &self,
        request: &AccessRequest,
        now: DateTime<Utc>,
    ) -> Option<ServiceError> {
        let client_id = request.actor.client_id()?;
        let mut refusals = self.refusals.guard();
        refusals
            .get_mut(client_id)?
            .answer(request, now, &self.limits)
    }

    /// Counts that a program brings the window forward. It counts for every connection of the
    /// program, so connecting again does not help.
    pub(crate) fn count_opening(
        &self,
        actor: &Actor,
        now: DateTime<Utc>,
    ) -> Result<(), ServiceError> {
        let Some(client_id) = actor.client_id() else {
            return Ok(());
        };
        let counts = TimeDelta::seconds(i64::from(self.limits.opening_seconds));
        let mut openings = self.openings.guard();
        let of_client = openings.entry(client_id.clone()).or_default();
        of_client.retain(|at| now - *at < counts);
        if of_client.len() >= self.limits.openings_max {
            return Err(ServiceError::new(
                ErrorCode::Busy,
                format!(
                    "This program opened Mirno {} times in the last {} seconds. The tab is still in Mirno.",
                    of_client.len(),
                    self.limits.opening_seconds
                ),
            ));
        }
        of_client.push_back(now);
        Ok(())
    }

    pub(crate) fn begin_session(&self, client: ClientRecord) -> Arc<PairedSession> {
        let session = Arc::new(PairedSession {
            id: ClientSessionId::generate(),
            client,
            asking: Asking::default(),
            views: Views::default(),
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
