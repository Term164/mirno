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
pub(crate) mod session;
#[cfg(all(test, unix))]
mod testing;
mod trouble;

pub use claude::ClaudeCode;
pub use codex::Codex;

use crate::{
    AgentProvider, ProgramChoice, Prompt, ProviderEvent, ToolHost,
    platform::{SUPPORTED, UNSUPPORTED},
};
use async_trait::async_trait;
use installation::Installation;
use mirno_contracts::{ErrorCode, Provider, ProviderStatus, ServiceError, TurnOutcome, defaults};
use mirno_link::{Gateway, LinkServer};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::{mpsc, watch};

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
        if !SUPPORTED {
            return Err(UNSUPPORTED.to_owned());
        }
        self.folder.as_deref().map_err(Clone::clone)
    }

    /// The link and the folder, for a program that reaches Mirno's tools over the link.
    fn ready(&self) -> Result<(&LinkServer, &Path), String> {
        Ok((self.gateway.link()?, self.folder()?))
    }
}

/// What differs between the programs. How they are found, shown and picked is the same for all.
#[async_trait]
trait LiveProgram: Send + Sync {
    fn installation(&self) -> &Installation;
    /// Whether it is there, recent enough and signed in.
    async fn status(&self) -> ProviderStatus;
    /// One answer, from a model the program offers. `None` leaves the choice to the program.
    async fn answer(
        &self,
        prompt: Prompt,
        model: Option<String>,
        tools: Arc<dyn ToolHost>,
        events: mpsc::Sender<ProviderEvent>,
        stop: watch::Receiver<bool>,
    ) -> Result<TurnOutcome, ServiceError>;
}

#[async_trait]
impl<P: LiveProgram> AgentProvider for P {
    fn at_start(&self) -> Option<Provider> {
        Some(self.installation().described(ProviderStatus::Checking))
    }

    fn program_choice(&self) -> Option<&ProgramChoice> {
        self.installation().choice()
    }

    async fn discover(&self) -> Provider {
        let status = self.status().await;
        self.installation().described(status)
    }

    async fn prompt(
        &self,
        prompt: Prompt,
        tools: Arc<dyn ToolHost>,
        events: mpsc::Sender<ProviderEvent>,
        stop: watch::Receiver<bool>,
    ) -> Result<TurnOutcome, ServiceError> {
        let model = self.installation().model_for(prompt.model.as_ref())?;
        self.answer(prompt, model, tools, events, stop).await
    }
}

/// Why no answer can start here.
fn unavailable(reason: impl Into<String>) -> ServiceError {
    ServiceError::new(ErrorCode::ProviderUnavailable, reason)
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
