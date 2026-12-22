use crate::{access::Wanted, util::Guard};
use mirno_contracts::{
    Actor, ConnectionId, ErrorCode, GrantAction, MessageId, MessagePart, ServiceError, TableRef,
    ThreadId, TurnId,
};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::{sync::watch, time::Instant};

pub(crate) struct TurnCtx {
    pub turn_id: TurnId,
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub provider_id: String,
    pub stop: watch::Sender<bool>,
    pub draft: Draft,
    /// Held while the draft is read and stored.
    pub storing: tokio::sync::Mutex<()>,
    /// Held while a person is asked for access. Keeps the last answer when it was a no.
    pub refusal: tokio::sync::Mutex<Option<Refusal>>,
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

/// The message as far as it is written. Every change has a number, so whoever reads it in the
/// middle knows which events it already holds.
#[derive(Default)]
pub(crate) struct Draft(Mutex<(Vec<MessagePart>, u32)>);

impl Draft {
    /// Changes the message and returns the number of the change.
    pub(crate) fn change(&self, change: impl FnOnce(&mut Vec<MessagePart>)) -> u32 {
        let mut draft = self.0.guard();
        change(&mut draft.0);
        draft.1 += 1;
        draft.1
    }

    /// The message and the number of its last change.
    pub(crate) fn read(&self) -> (Vec<MessagePart>, u32) {
        self.0.guard().clone()
    }
}

impl TurnCtx {
    /// Who acts in this turn.
    pub(crate) fn actor(&self) -> Actor {
        Actor::Agent {
            provider_id: self.provider_id.clone(),
            thread_id: self.thread_id.clone(),
        }
    }

    pub(crate) fn stopped(&self) -> bool {
        *self.stop.borrow()
    }
}

/// The turns in progress, at most one for each thread.
#[derive(Default)]
pub(crate) struct Turns {
    map: Mutex<HashMap<ThreadId, Arc<TurnCtx>>>,
    /// Goes up when a turn begins or ends.
    generation: AtomicU64,
}

impl Turns {
    pub(crate) fn begin(&self, turn: Arc<TurnCtx>) -> Result<(), ServiceError> {
        let mut map = self.map.guard();
        if map.contains_key(&turn.thread_id) {
            return Err(ServiceError::new(
                ErrorCode::Busy,
                "The agent is still answering. Stop it or wait for it to finish.",
            ));
        }
        map.insert(turn.thread_id.clone(), turn);
        self.generation.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    pub(crate) fn end(&self, thread: &ThreadId) {
        let mut map = self.map.guard();
        map.remove(thread);
        self.generation.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn get(&self, thread: &ThreadId) -> Option<Arc<TurnCtx>> {
        self.map.guard().get(thread).cloned()
    }

    /// The turn of a thread and a number that stays the same until any turn begins or ends.
    pub(crate) fn observe(&self, thread: &ThreadId) -> (Option<Arc<TurnCtx>>, u64) {
        let map = self.map.guard();
        (
            map.get(thread).cloned(),
            self.generation.load(Ordering::SeqCst),
        )
    }

    pub(crate) fn stop_all(&self) {
        for turn in self.map.guard().values() {
            let _ = turn.stop.send(true);
        }
    }
}
