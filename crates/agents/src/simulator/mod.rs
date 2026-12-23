//! A deterministic stand-in for a coding agent.
//!
//! It drives the real [`ToolHost`] and writes every figure from the views the host returns.
//! It cannot approve or commit anything, because no such tool exists. People see it in
//! development, so its text follows the voice rules in the design language.

mod data;
mod read;
mod scenarios;
mod sql;
mod turn;

use crate::{AgentProvider, Prompt, ProviderEvent, ToolHost};
use async_trait::async_trait;
use mirno_contracts::{Provider, ProviderCapabilities, ProviderStatus, ServiceError, TurnOutcome};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use turn::Turn;

pub use data::{ScenarioKind, normalise};
pub use sql::{
    AccountsShape, Statement, active_test_accounts, disable_accounts, signup_change, weekly_signups,
};

pub const SIMULATOR_ID: &str = "simulator";

#[derive(Debug, Clone, Copy)]
pub struct SimulatorConfig {
    /// Pause between text chunks, so streaming is visible and stop has something to interrupt.
    pub chunk_delay: Duration,
}

impl Default for SimulatorConfig {
    fn default() -> Self {
        Self {
            chunk_delay: Duration::from_millis(
                mirno_contracts::defaults().simulator.chunk_delay_ms,
            ),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Simulator {
    config: SimulatorConfig,
}

impl Simulator {
    #[must_use]
    pub fn new(config: SimulatorConfig) -> Self {
        Self { config }
    }

    /// The scenario a prompt selects, or `None` when the fallback answers it.
    #[must_use]
    pub fn scenario_for(prompt: &str) -> Option<ScenarioKind> {
        data::data().select(prompt)
    }

    /// The prompts the simulator answers, as written in the scenario file.
    #[must_use]
    pub fn example_prompts() -> &'static [String] {
        &data::data().examples
    }
}

#[async_trait]
impl AgentProvider for Simulator {
    async fn discover(&self) -> Provider {
        Provider {
            id: SIMULATOR_ID.to_owned(),
            name: "Simulated agent".to_owned(),
            status: ProviderStatus::Ready {
                version: env!("CARGO_PKG_VERSION").to_owned(),
            },
            capabilities: ProviderCapabilities {
                resume: false,
                partial_text: true,
                interrupt: true,
                isolated: true,
            },
            program: None,
            leaves_device: false,
            models: Vec::new(),
            disclosure: None,
            examples: Self::example_prompts().to_vec(),
        }
    }

    async fn prompt(
        &self,
        prompt: Prompt,
        tools: Arc<dyn ToolHost>,
        events: mpsc::Sender<ProviderEvent>,
        stop: watch::Receiver<bool>,
    ) -> Result<TurnOutcome, ServiceError> {
        let mut turn = Turn::new(
            tools.as_ref(),
            &events,
            stop,
            self.config.chunk_delay,
            &prompt,
        );
        let kind = data::data().select(&prompt.text);
        tracing::debug!(?kind, "simulator scenario selected");
        let run = scenarios::run(&mut turn, kind).await;
        Ok(match run {
            Ok(()) => TurnOutcome::Completed,
            Err(halt) => turn.finish(halt).await,
        })
    }

    async fn shutdown(&self) {}
}

#[cfg(test)]
mod tests;
