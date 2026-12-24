//! One turn: tool calls and text, both interruptible at every await.

use super::data::{data, fill};
use crate::{About, Attached, Prompt, ProviderEvent, ToolHost, live::session::Speech};
use chrono::{DateTime, Utc};
use mirno_contracts::{Connection, ErrorCode, ServiceError, ToolCall, ToolOutput, TurnOutcome};
use std::future::Future;
use std::time::Duration;
use tokio::sync::{mpsc, watch};

/// Why a scenario ended early.
#[derive(Debug)]
pub enum Halt {
    Stopped,
    /// The host refused a call. `action` is a phrase such as "run that query".
    Denied {
        action: String,
    },
    Failed {
        action: String,
        error: ServiceError,
    },
    /// A view was missing or did not have the columns the scenario needs.
    Unreadable {
        what: String,
    },
}

pub struct Turn<'a> {
    tools: &'a dyn ToolHost,
    events: &'a mpsc::Sender<ProviderEvent>,
    stop: watch::Receiver<bool>,
    delay: Duration,
    speech: Speech,
    pub connection: &'a Connection,
    pub question: &'a str,
    pub attached: &'a [Attached],
    pub about: Option<&'a About>,
    pub now: DateTime<Utc>,
}

/// Resolves once `stop` is true. Never resolves if the sender is gone.
async fn stopped(stop: &mut watch::Receiver<bool>) {
    loop {
        if *stop.borrow_and_update() {
            return;
        }
        if stop.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
}

impl<'a> Turn<'a> {
    pub fn new(
        tools: &'a dyn ToolHost,
        events: &'a mpsc::Sender<ProviderEvent>,
        stop: watch::Receiver<bool>,
        delay: Duration,
        prompt: &'a Prompt,
    ) -> Self {
        Self {
            tools,
            events,
            stop,
            delay,
            speech: Speech::default(),
            connection: &prompt.connection,
            question: &prompt.text,
            attached: &prompt.attached,
            about: prompt.about.as_ref(),
            now: prompt.now,
        }
    }

    /// Runs a future unless a stop arrives first. Dropping the future cancels it.
    async fn guard<T>(&mut self, work: impl Future<Output = T>) -> Result<T, Halt> {
        if *self.stop.borrow() {
            return Err(Halt::Stopped);
        }
        tokio::select! {
            biased;
            () = stopped(&mut self.stop) => Err(Halt::Stopped),
            value = work => Ok(value),
        }
    }

    /// Calls a tool. Refusals and failures end the scenario with a plain explanation.
    pub async fn call(&mut self, action: &str, call: ToolCall) -> Result<ToolOutput, Halt> {
        match self.try_call(call).await? {
            Ok(output) => Ok(output),
            Err(error) => Err(classify(action, error)),
        }
    }

    /// Calls a tool and hands back the host's error so the scenario can read it.
    /// A stop still ends the turn.
    pub async fn try_call(
        &mut self,
        call: ToolCall,
    ) -> Result<Result<ToolOutput, ServiceError>, Halt> {
        let tools = self.tools;
        self.guard(tools.call(call)).await
    }

    /// Sends one chunk of text. Chunks after the first start a new paragraph.
    pub async fn say(&mut self, text: &str) -> Result<(), Halt> {
        let chunk = self.speech.part(text);
        let events = self.events;
        match self.guard(events.send(ProviderEvent::Text(chunk))).await? {
            Ok(()) => Ok(()),
            // Nobody is listening any more.
            Err(_) => Err(Halt::Stopped),
        }
    }

    /// Sends paragraphs as separate chunks with a pause between them.
    pub async fn say_all(&mut self, paragraphs: &[String]) -> Result<(), Halt> {
        for text in paragraphs.iter().filter(|p| !p.is_empty()) {
            self.pause().await?;
            self.say(text).await?;
        }
        Ok(())
    }

    async fn pause(&mut self) -> Result<(), Halt> {
        if self.delay.is_zero() {
            return Ok(());
        }
        let delay = self.delay;
        self.guard(tokio::time::sleep(delay)).await
    }

    /// Explains how the turn ended and returns the outcome to report.
    pub async fn finish(&mut self, halt: Halt) -> TurnOutcome {
        let text = &data().text;
        let (message, outcome) = match halt {
            Halt::Stopped => return TurnOutcome::Stopped,
            Halt::Denied { action } => (
                fill(&text.denied, &[("action", &action)]),
                TurnOutcome::Completed,
            ),
            Halt::Failed { action, error } => (
                fill(
                    &text.failed,
                    &[("action", &action), ("reason", &sentence(&error.message))],
                ),
                TurnOutcome::Failed,
            ),
            Halt::Unreadable { what } => (
                fill(&text.unreadable, &[("what", &what)]),
                TurnOutcome::Failed,
            ),
        };
        match self.say(&message).await {
            Ok(()) => outcome,
            Err(_) => TurnOutcome::Stopped,
        }
    }
}

pub fn classify(action: &str, error: ServiceError) -> Halt {
    match error.code {
        ErrorCode::PermissionDenied | ErrorCode::GrantRequired | ErrorCode::GrantExpired => {
            Halt::Denied {
                action: action.to_owned(),
            }
        }
        _ => Halt::Failed {
            action: action.to_owned(),
            error,
        },
    }
}

/// Ends a message with a full stop unless it already ends a sentence.
pub fn sentence(text: &str) -> String {
    let text = text.trim();
    if text.ends_with(['.', '!', '?']) {
        text.to_owned()
    } else {
        format!("{text}.")
    }
}
