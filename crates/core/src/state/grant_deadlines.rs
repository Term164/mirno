use crate::util::Guard;
use mirno_contracts::GrantId;
use std::{collections::HashMap, sync::Mutex, time::Duration};
use tokio::time::Instant;

/// The monotonic end of every grant made in this run. A grant without an entry has ended, and
/// setting the wall clock back never extends one.
#[derive(Default)]
pub(crate) struct GrantDeadlines {
    map: Mutex<HashMap<GrantId, Instant>>,
}

impl GrantDeadlines {
    pub(crate) fn start(&self, id: &GrantId, lasts: Duration) {
        let now = Instant::now();
        let mut map = self.map.guard();
        // A grant without a deadline counts as ended, so past ones need not be kept.
        map.retain(|_, end| *end > now);
        map.insert(id.clone(), now + lasts);
    }

    pub(crate) fn end(&self, id: &GrantId) {
        self.map.guard().remove(id);
    }

    pub(crate) fn of(&self, id: &GrantId) -> Option<Instant> {
        self.map.guard().get(id).copied()
    }

    pub(crate) fn has_ended(&self, id: &GrantId, at: Instant) -> bool {
        self.of(id).is_none_or(|end| at >= end)
    }
}
