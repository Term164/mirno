use crate::util::Guard;
use mirno_contracts::{Actor, ErrorCode, MessageId, MessagePart, ServiceError, ThreadId, TurnId};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tokio::sync::watch;

pub(crate) struct TurnCtx {
    pub turn_id: TurnId,
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub provider_id: String,
    pub stop: watch::Sender<bool>,
    pub parts: Mutex<Vec<MessagePart>>,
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
        Ok(())
    }

    pub(crate) fn end(&self, thread: &ThreadId) {
        self.map.guard().remove(thread);
    }

    pub(crate) fn get(&self, thread: &ThreadId) -> Option<Arc<TurnCtx>> {
        self.map.guard().get(thread).cloned()
    }

    pub(crate) fn stop_all(&self) {
        for turn in self.map.guard().values() {
            let _ = turn.stop.send(true);
        }
    }
}
