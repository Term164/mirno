//! Provider adapters. A provider only sees the tool host it is given; it never sees a database.

mod choice;
pub mod live;
mod platform;
pub mod simulator;

pub use choice::ProgramChoice;
pub use mirno_link::ToolHost;

use async_trait::async_trait;
use mirno_contracts::{
    Connection, Provider, QueryParam, ResultColumn, ServiceError, TableRef, ThreadId, TurnOutcome,
};
use std::sync::Arc;
use tokio::sync::{mpsc, watch};

#[derive(Debug, Clone, PartialEq)]
pub enum ProviderEvent {
    Text(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speaker {
    Person,
    Agent,
    /// The person, about a part that another agent answered.
    Summary,
}

/// Something said earlier in the conversation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Said {
    pub by: Speaker,
    pub text: String,
}

/// A tab the person attached, reduced to what this provider may have.
#[derive(Debug, Clone, PartialEq)]
pub struct Attached {
    /// What a model reads about the tab.
    pub line: String,
    /// The query behind its last result. `None` when there is none, or this provider may not have it.
    pub query: Option<AttachedQuery>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AttachedQuery {
    pub sql: String,
    pub params: Vec<QueryParam>,
    /// Without the restricted ones.
    pub columns: Vec<ResultColumn>,
}

/// The thing on screen that a question is about. The person sent it along themselves.
#[derive(Debug, Clone, PartialEq)]
pub struct About {
    /// What a model reads about it.
    pub line: String,
    pub topic: Topic,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Topic {
    Statement {
        sql: String,
        params: Vec<QueryParam>,
        problem: Option<String>,
    },
    Table(TableRef),
    Change {
        sql: String,
        /// How many rows its preview found. `None` without one.
        rows: Option<usize>,
    },
    /// Areas of the map, each with its tables. The first one is what the area is known by.
    Areas(Vec<Vec<TableRef>>),
}

pub struct Prompt {
    pub thread_id: ThreadId,
    pub text: String,
    pub model: Option<String>,
    /// How hard the model thinks. `None` leaves that to the provider.
    pub effort: Option<String>,
    /// Seeds new work. The agent still names a connection on every call.
    pub connection: Connection,
    /// What this provider and the person said before, oldest first, with the summaries the person
    /// checked of what other providers answered.
    pub history: Vec<Said>,
    pub attached: Vec<Attached>,
    pub about: Option<About>,
    pub now: chrono::DateTime<chrono::Utc>,
}

#[async_trait]
pub trait AgentProvider: Send + Sync {
    /// What is known without looking, for a provider that takes a moment to look. Mirno then opens
    /// at once and looks in the background.
    fn at_start(&self) -> Option<Provider> {
        None
    }
    /// Where the program a person picks goes. `None` for a provider that has none to pick. One that
    /// has it is also known from [`Self::at_start`], so that a choice finds it before Mirno looked.
    fn program_choice(&self) -> Option<&ProgramChoice> {
        None
    }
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
}
