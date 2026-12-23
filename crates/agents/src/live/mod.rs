//! Agents a person has installed themselves. Mirno starts their unmodified program, gives it
//! Mirno's tools and nothing else, and leaves the sign-in to it.
//!
//! A program runs for one answer. What was said before comes from Mirno's own encrypted store, so
//! no second copy of a conversation is kept by the program, and stopping leaves nothing behind.

mod briefing;
mod claude;
mod codex;
mod gate;
mod installation;
mod process;
mod program;
#[cfg(all(test, unix))]
mod testing;
mod trouble;

pub use claude::ClaudeCode;
pub use codex::Codex;

use crate::AgentProvider;
use mirno_contracts::defaults;
use mirno_link::{Gateway, LinkServer};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

/// What every live provider needs from the host.
pub struct Surroundings {
    gateway: Arc<Gateway>,
    /// An empty folder the programs run in, so there is nothing of the person around them. Or why
    /// there is none.
    folder: Result<PathBuf, String>,
}

impl Surroundings {
    /// Never fails: a provider that lacks something says so when it is asked for its status.
    #[must_use]
    pub fn prepare(data_dir: &Path, gateway: Arc<Gateway>) -> Self {
        let folder = data_dir.join(&defaults().agents.folder);
        let made = std::fs::create_dir_all(&folder);
        if let Err(error) = &made {
            tracing::warn!(%error, "agents have no folder to run in");
        }
        Self {
            gateway,
            folder: made
                .map(|()| folder)
                .map_err(|_| "Mirno could not make a folder for agents to run in.".to_owned()),
        }
    }

    /// The folder programs run in, or why no agent can work here.
    fn folder(&self) -> Result<&Path, String> {
        if cfg!(not(unix)) {
            return Err(
                "Mirno cannot end everything an agent starts on this system yet.".to_owned(),
            );
        }
        self.folder.as_deref().map_err(Clone::clone)
    }

    /// The link and the folder, for a program that reaches Mirno's tools over the link.
    fn ready(&self) -> Result<(&LinkServer, &Path), String> {
        Ok((self.gateway.link()?, self.folder()?))
    }
}

/// Every live provider this version supports.
#[must_use]
pub fn providers(data_dir: &Path, gateway: Arc<Gateway>) -> Vec<Arc<dyn AgentProvider>> {
    let surroundings = Arc::new(Surroundings::prepare(data_dir, gateway));
    vec![
        Arc::new(ClaudeCode::new(Arc::clone(&surroundings))),
        Arc::new(Codex::new(surroundings)),
    ]
}
