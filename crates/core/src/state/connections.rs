use crate::runtime::ConnRuntime;
use mirno_contracts::ConnectionId;
use std::{
    collections::HashMap,
    sync::{Arc, PoisonError, RwLock},
};

/// The connection runtimes that may be used now.
#[derive(Default)]
pub(crate) struct Connections {
    map: RwLock<HashMap<ConnectionId, Arc<ConnRuntime>>>,
}

impl Connections {
    pub(crate) fn get(&self, id: &ConnectionId) -> Option<Arc<ConnRuntime>> {
        self.map
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned()
    }

    /// Every runtime, by the name people see.
    pub(crate) fn all(&self) -> Vec<Arc<ConnRuntime>> {
        let mut all: Vec<_> = self
            .map
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        all.sort_by_cached_key(|rt| (rt.name(), rt.id().clone()));
        all
    }

    /// Makes `rt` the runtime for its connection and returns the one it replaces. The old one is
    /// retired under the lock that hands out runtimes, so nobody can be given it afterwards.
    pub(crate) fn install(&self, rt: Arc<ConnRuntime>) -> Option<Arc<ConnRuntime>> {
        let mut map = self.map.write().unwrap_or_else(PoisonError::into_inner);
        map.insert(rt.id().clone(), rt).inspect(|old| old.retire())
    }

    /// Takes a runtime out and retires it, under the same lock.
    pub(crate) fn remove(&self, id: &ConnectionId) -> Option<Arc<ConnRuntime>> {
        let mut map = self.map.write().unwrap_or_else(PoisonError::into_inner);
        map.remove(id).inspect(|old| old.retire())
    }
}
