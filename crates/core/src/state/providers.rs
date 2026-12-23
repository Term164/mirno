use mirno_agents::AgentProvider;
use mirno_contracts::{Provider, ProviderStatus};
use std::{
    path::PathBuf,
    sync::{Arc, PoisonError, RwLock},
};
use tokio::task::JoinSet;

struct Entry {
    adapter: Arc<dyn AgentProvider>,
    /// What the last look found, or what is known without one.
    found: RwLock<Option<Provider>>,
    /// Held while Mirno looks, so that a look that began before a change never ends after one
    /// that began later.
    looking: tokio::sync::Mutex<()>,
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

    fn set_found(&self, provider: Option<Provider>) {
        *self.found.write().unwrap_or_else(PoisonError::into_inner) = provider;
    }

    async fn look(&self) {
        let _alone = self.looking.lock().await;
        self.look_alone().await;
    }

    /// For whoever holds `looking`.
    async fn look_alone(&self) {
        let found = self.adapter.discover().await;
        if let (Some(choice), ProviderStatus::Ready { .. }) =
            (self.adapter.program_choice(), &found.status)
        {
            choice.found_ready();
        }
        self.set_found(Some(found));
    }

    /// Forgets what was found, so that nothing starts a program that was not looked at.
    fn start_over_with(&self, program: Option<PathBuf>) {
        if let Some(choice) = self.adapter.program_choice() {
            choice.set(program);
            self.set_found(self.adapter.at_start());
        }
    }
}

async fn look(entries: Vec<Arc<Entry>>) {
    let mut looking = JoinSet::new();
    for entry in entries {
        looking.spawn(async move { entry.look().await });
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
                    Arc::new(Entry {
                        adapter,
                        found,
                        looking: tokio::sync::Mutex::default(),
                    })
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

    /// Takes a choice from an earlier run back, before anything is looked for.
    pub(crate) fn restore_program(&self, id: &str, program: PathBuf) {
        let Some(entry) = self.entry(id) else { return };
        entry.start_over_with(Some(program));
    }

    /// Takes the program a person picked, or with `None` the one Mirno finds, and looks at it.
    /// `None` when there is no such provider.
    pub(crate) async fn use_program(&self, id: &str, program: Option<PathBuf>) -> Option<Provider> {
        let entry = Arc::clone(self.entry(id)?);
        let _alone = entry.looking.lock().await;
        entry.start_over_with(program);
        entry.look_alone().await;
        entry.found()
    }

    fn entry(&self, id: &str) -> Option<&Arc<Entry>> {
        let has_id = |entry: &&Arc<Entry>| entry.found().is_some_and(|p| p.id == id);
        self.entries.iter().find(has_id)
    }

    pub(crate) fn list(&self) -> Vec<Provider> {
        self.entries
            .iter()
            .filter_map(|entry| entry.found())
            .collect()
    }

    pub(crate) fn get(&self, id: &str) -> Option<(Arc<dyn AgentProvider>, Provider)> {
        let entry = self.entry(id)?;
        Some((Arc::clone(&entry.adapter), entry.found()?))
    }

    pub(crate) async fn shutdown(&self) {
        for entry in &self.entries {
            entry.adapter.shutdown().await;
        }
    }
}
