//! Provider adapters. A provider only sees the tool host it is given; it never sees a database.

pub mod simulator;

use async_trait::async_trait;
use mirno_contracts::{
    Connection, Provider, ServiceError, ThreadId, ToolCall, ToolOutput, TurnOutcome,
};
use std::sync::Arc;
use tokio::sync::{mpsc, watch};

/// The service side of a tool call. The actor is fixed when the host is created.
#[async_trait]
pub trait ToolHost: Send + Sync {
    async fn call(&self, call: ToolCall) -> Result<ToolOutput, ServiceError>;
}

#[derive(Debug, Clone, PartialEq)]
pub enum ProviderEvent {
    Text(String),
    Notice(String),
}

pub struct Prompt {
    pub thread_id: ThreadId,
    pub text: String,
    pub model: Option<String>,
    /// Seeds new work. The agent still names a connection on every call.
    pub connection: Connection,
    /// Reviewed context lines, already filtered for what may leave the device.
    pub context: Vec<String>,
    pub now: chrono::DateTime<chrono::Utc>,
}

#[async_trait]
pub trait AgentProvider: Send + Sync {
    /// Checks installation, version and sign-in without starting a session.
    async fn discover(&self) -> Provider;
    /// Runs one turn to completion. Resumes the provider session for the thread when supported.
    /// Must return promptly with `Stopped` once `stop` becomes true, leaving no child process.
    async fn prompt(
        &self,
        prompt: Prompt,
        tools: Arc<dyn ToolHost>,
        events: mpsc::Sender<ProviderEvent>,
        stop: watch::Receiver<bool>,
    ) -> Result<TurnOutcome, ServiceError>;
    async fn shutdown(&self);
}
