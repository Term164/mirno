use mirno_agents::AgentProvider;
use mirno_contracts::Provider;
use std::sync::{Arc, PoisonError, RwLock};
use tokio::task::JoinSet;

struct Entry {
    adapter: Arc<dyn AgentProvider>,
    /// What the last look found, or what is known without one.
    found: RwLock<Option<Provider>>,
}

/// The agent providers, each with what is known about its installation.
pub(crate) struct Providers {
    entries: Vec<Arc<Entry>>,
}

impl Entry {
    fn found(&self) -> Option<Provider> {
        self.found
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

async fn look(entries: Vec<Arc<Entry>>) {
    let mut looking = JoinSet::new();
    for entry in entries {
        looking.spawn(async move {
            let found = entry.adapter.discover().await;
            *entry.found.write().unwrap_or_else(PoisonError::into_inner) = Some(found);
        });
    }
    while looking.join_next().await.is_some() {}
}

impl Providers {
    pub(crate) fn new(adapters: Vec<Arc<dyn AgentProvider>>) -> Self {
        Self {
            entries: adapters
                .into_iter()
                .map(|adapter| {
                    let found = RwLock::new(adapter.at_start());
                    Arc::new(Entry { adapter, found })
                })
                .collect(),
        }
    }

    /// Looks for every provider at the same time, because one can take seconds.
    pub(crate) async fn refresh(&self) {
        look(self.entries.clone()).await;
    }

    /// Looks for those nothing is known about yet. The others are left for later.
    pub(crate) async fn refresh_unknown(&self) {
        let unknown = |entry: &&Arc<Entry>| entry.found().is_none();
        look(self.entries.iter().filter(unknown).cloned().collect()).await;
    }

    pub(crate) fn list(&self) -> Vec<Provider> {
        self.entries
            .iter()
            .filter_map(|entry| entry.found())
            .collect()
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
