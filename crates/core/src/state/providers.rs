use mirno_agents::AgentProvider;
use mirno_contracts::Provider;
use std::sync::{Arc, PoisonError, RwLock};

struct Entry {
    adapter: Arc<dyn AgentProvider>,
    /// What the last look found. `None` before the first one.
    found: RwLock<Option<Provider>>,
}

/// The agent providers, each with what is known about its installation.
pub(crate) struct Providers {
    entries: Vec<Entry>,
}

impl Entry {
    fn found(&self) -> Option<Provider> {
        self.found
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

impl Providers {
    pub(crate) fn new(adapters: Vec<Arc<dyn AgentProvider>>) -> Self {
        Self {
            entries: adapters
                .into_iter()
                .map(|adapter| Entry {
                    adapter,
                    found: RwLock::new(None),
                })
                .collect(),
        }
    }

    pub(crate) async fn refresh(&self) {
        for entry in &self.entries {
            let found = entry.adapter.discover().await;
            *entry.found.write().unwrap_or_else(PoisonError::into_inner) = Some(found);
        }
    }

    pub(crate) fn list(&self) -> Vec<Provider> {
        self.entries.iter().filter_map(Entry::found).collect()
    }

    pub(crate) fn get(&self, id: &str) -> Option<(Arc<dyn AgentProvider>, Provider)> {
        self.entries.iter().find_map(|entry| {
            let found = entry.found().filter(|p| p.id == id)?;
            Some((Arc::clone(&entry.adapter), found))
        })
    }

    pub(crate) async fn shutdown(&self) {
        for entry in &self.entries {
            entry.adapter.shutdown().await;
        }
    }
}
