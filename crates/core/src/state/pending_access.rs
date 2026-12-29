use crate::util::{Guard, not_found};
use mirno_contracts::{AccessRequest, AccessRequestId, ConnectionId, ErrorCode, ServiceError};
use std::{collections::HashMap, sync::Mutex};
use tokio::sync::oneshot;

pub(crate) enum AccessAnswer {
    Allowed,
    /// The person said no.
    Declined,
    /// It ended without the person's yes, for the reason given.
    Denied(String),
}

struct Entry {
    request: AccessRequest,
    /// The database that was known when it was asked for.
    known: Option<String>,
    answer: oneshot::Sender<AccessAnswer>,
    /// The trusted confirmation is on screen.
    prompting: bool,
}

/// A request whose confirmation is on screen. However that ends, the request is then off the table,
/// so it cannot stay marked.
pub(crate) struct Prompt<'a> {
    table: &'a PendingAccess,
    pub request: AccessRequest,
    pub known: Option<String>,
}

impl Prompt<'_> {
    /// The way to answer it. `None` when it was withdrawn in the meantime.
    pub(crate) fn end(self) -> Option<oneshot::Sender<AccessAnswer>> {
        self.table.take(&self.request.id)
    }
}

impl Drop for Prompt<'_> {
    fn drop(&mut self) {
        self.table.take(&self.request.id);
    }
}

/// Access requests that wait for a person.
#[derive(Default)]
pub(crate) struct PendingAccess {
    map: Mutex<HashMap<AccessRequestId, Entry>>,
}

impl PendingAccess {
    pub(crate) fn open(
        &self,
        request: AccessRequest,
        known: Option<String>,
    ) -> oneshot::Receiver<AccessAnswer> {
        let (answer, waiting) = oneshot::channel();
        self.map.guard().insert(
            request.id.clone(),
            Entry {
                request,
                known,
                answer,
                prompting: false,
            },
        );
        waiting
    }

    pub(crate) fn is_open(&self, id: &AccessRequestId) -> bool {
        self.map.guard().contains_key(id)
    }

    pub(crate) fn request(&self, id: &AccessRequestId) -> Option<AccessRequest> {
        self.map.guard().get(id).map(|entry| entry.request.clone())
    }

    /// The open requests of paired programs, oldest first. No conversation shows them.
    pub(crate) fn of_clients(&self) -> Vec<AccessRequest> {
        let map = self.map.guard();
        let mut open: Vec<_> = map
            .values()
            .map(|entry| &entry.request)
            .filter(|request| request.actor.session_id().is_some())
            .cloned()
            .collect();
        open.sort_by(|a, b| a.id.cmp(&b.id));
        open
    }

    /// Marks the request as being confirmed, so it is confirmed once at a time.
    pub(crate) fn begin_prompt(&self, id: &AccessRequestId) -> Result<Prompt<'_>, ServiceError> {
        match self.map.guard().get_mut(id) {
            None => Err(not_found("access request")),
            Some(entry) if entry.prompting => Err(ServiceError::new(
                ErrorCode::Busy,
                "This request is already waiting for confirmation.",
            )),
            Some(entry) => {
                entry.prompting = true;
                Ok(Prompt {
                    table: self,
                    request: entry.request.clone(),
                    known: entry.known.clone(),
                })
            }
        }
    }

    /// Takes the request off the table, with the way to answer it.
    pub(crate) fn take(&self, id: &AccessRequestId) -> Option<oneshot::Sender<AccessAnswer>> {
        self.map.guard().remove(id).map(|entry| entry.answer)
    }

    /// Denies a request without a prompt. False when it is no longer open.
    pub(crate) fn deny(&self, id: &AccessRequestId, reason: &str) -> bool {
        match self.take(id) {
            Some(answer) => {
                let _ = answer.send(AccessAnswer::Denied(reason.to_owned()));
                true
            }
            None => false,
        }
    }

    /// Answers a request with the person's no. False when it is no longer open.
    pub(crate) fn decline(&self, id: &AccessRequestId) -> bool {
        match self.take(id) {
            Some(answer) => {
                let _ = answer.send(AccessAnswer::Declined);
                true
            }
            None => false,
        }
    }

    pub(crate) fn deny_all(&self, reason: &str) {
        self.deny_where(reason, |_| true);
    }

    /// Denies what is asked about one connection.
    pub(crate) fn deny_on(&self, connection: &ConnectionId, reason: &str) {
        self.deny_where(reason, |request| {
            request.target.connection_id == *connection
        });
    }

    fn deny_where(&self, reason: &str, ends: impl Fn(&AccessRequest) -> bool) {
        let open: Vec<_> = self
            .map
            .guard()
            .values()
            .filter(|entry| ends(&entry.request))
            .map(|entry| entry.request.id.clone())
            .collect();
        for id in open {
            self.deny(&id, reason);
        }
    }
}
