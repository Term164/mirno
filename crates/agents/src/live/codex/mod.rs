//! Codex, through `codex app-server`, its documented interface for other apps.
//!
//! Codex calls Mirno's tools over the same pipe it speaks through. It therefore needs no key, and
//! what it says and what it does arrive in order.

mod calls;
mod wire;

use super::{
    Surroundings, briefing, installation::Installation, process::Running, trouble::failed,
};
use crate::{AgentProvider, ProgramChoice, Prompt, ProviderEvent, ToolHost};
use async_trait::async_trait;
use calls::Calls;
use mirno_contracts::{
    ErrorCode, Provider, ProviderStatus, ServiceError, TurnOutcome, defaults, tool_definitions,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::{Arc, PoisonError, RwLock},
    time::Duration,
};
use tokio::sync::{mpsc, watch};
use wire::Heard;

pub struct Codex {
    surroundings: Arc<Surroundings>,
    installation: Installation,
    /// What Codex listed when Mirno last looked. The first one is its own choice.
    models: RwLock<Vec<String>>,
}

/// Only what is needed. The answer also holds an address and a plan.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SignIn {
    account: Option<Value>,
    requires_openai_auth: bool,
}

#[derive(Deserialize)]
struct Models {
    data: Vec<Model>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Model {
    model: String,
    is_default: bool,
}

/// How a session began. What a version does not tell counts as not isolated.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Started {
    #[serde(default)]
    isolated_dynamic_tools: bool,
    instruction_sources: Option<Vec<Value>>,
    thread: Thread,
}

#[derive(Deserialize)]
struct Thread {
    id: String,
    #[serde(default)]
    ephemeral: bool,
}

impl Started {
    /// Nothing but Mirno's tools, nothing the person told Codex elsewhere, and nothing saved.
    fn is_isolated(&self) -> bool {
        self.isolated_dynamic_tools
            && self.thread.ephemeral
            && self.instruction_sources.as_ref().is_some_and(Vec::is_empty)
    }
}

/// A program that has been greeted.
struct Session {
    running: Running,
    requests: u64,
}

/// What people call it.
fn name() -> &'static str {
    &defaults().agents.codex.name
}

fn broken(error: std::io::Error) -> ServiceError {
    tracing::warn!(%error, "the pipe to Codex broke");
    failed(format!("{} stopped unexpectedly.", name()))
}

fn not_isolated() -> ServiceError {
    ServiceError::new(
        ErrorCode::ProviderUnavailable,
        format!(
            "{} used something that is not one of Mirno's tools, so Mirno stopped it.",
            name()
        ),
    )
}

/// The sentence for a request that Codex did not accept or answered in a way Mirno does not know.
fn refused(what: &str) -> ServiceError {
    failed(format!("{} did not {what}.", name()))
}

impl Session {
    /// Sends a request and returns its number.
    async fn request(&mut self, method: &str, params: Value) -> Result<u64, ServiceError> {
        self.requests += 1;
        let request = json!({ "id": self.requests, "method": method, "params": params });
        self.running
            .say(&request.to_string())
            .await
            .map_err(broken)?;
        Ok(self.requests)
    }

    async fn hear(&mut self) -> Result<Heard, ServiceError> {
        let line = self.running.hear().await.map_err(broken)?;
        line.map(|line| wire::read(&line))
            .ok_or_else(|| failed(format!("{} stopped before it was done.", name())))
    }

    /// Asks for something before there is a question, when nothing else can be going on.
    async fn ask<T: DeserializeOwned>(
        &mut self,
        method: &str,
        params: Value,
        what: &str,
    ) -> Result<T, ServiceError> {
        let asked = self.request(method, params).await?;
        loop {
            match self.hear().await? {
                Heard::Answer { id, result } if id == asked => {
                    return result
                        .and_then(|result| serde_json::from_value(result).ok())
                        .ok_or_else(|| refused(what));
                }
                Heard::Call(_) | Heard::NotIsolated => return Err(not_isolated()),
                _ => {}
            }
        }
    }

    async fn greet(&mut self) -> Result<(), ServiceError> {
        let hello = json!({
            "clientInfo": {
                "name": defaults().product.slug,
                "title": defaults().product.name,
                "version": env!("CARGO_PKG_VERSION"),
            },
            // Sessions with only the tools of the app are part of it.
            "capabilities": { "experimentalApi": true },
        });
        self.ask::<Value>("initialize", hello, "start").await?;
        let ready = json!({ "method": "initialized" }).to_string();
        self.running.say(&ready).await.map_err(broken)
    }

    /// Begins a session that has Mirno's tools and nothing else, and returns its id.
    async fn begin(
        &mut self,
        prompt: &Prompt,
        model: Option<String>,
    ) -> Result<String, ServiceError> {
        self.greet().await?;
        let tools: Vec<Value> = tool_definitions()
            .iter()
            .map(|tool| {
                json!({
                    "type": "function",
                    "name": tool.name,
                    "description": tool.description,
                    "inputSchema": tool.input_schema,
                })
            })
            .collect();
        let session = json!({
            "isolatedDynamicTools": true,
            "dynamicTools": tools,
            "environments": [],
            "ephemeral": true,
            "approvalPolicy": "never",
            "sandbox": "read-only",
            "model": model,
            "baseInstructions": briefing::instructions(prompt),
            // Has to be there, or Codex would add those of the person.
            "developerInstructions": "",
        });
        let what = "start a session with only Mirno's tools";
        let started: Started = self.ask("thread/start", session, what).await?;
        if !started.is_isolated() {
            return Err(ServiceError::new(
                ErrorCode::ProviderUnavailable,
                format!(
                    "{} started with more than Mirno's tools, so Mirno stopped it.",
                    name()
                ),
            ));
        }
        Ok(started.thread.id)
    }

    /// Asks the question and passes the answer on until Codex is done.
    async fn converse(
        &mut self,
        prompt: &Prompt,
        thread: &str,
        calls: &mut Calls,
        events: &mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ServiceError> {
        let question = json!({
            "threadId": thread,
            "input": [{ "type": "text", "text": briefing::message(prompt) }],
        });
        let asked = self.request("turn/start", question).await?;
        let mut spoke = false;
        loop {
            let heard = tokio::select! {
                answer = calls.answered() => {
                    let answer = answer.ok_or_else(|| failed("A tool call broke down."))?;
                    self.running.say(&answer).await.map_err(broken)?;
                    continue;
                }
                heard = self.hear() => heard?,
            };
            let text = match heard {
                Heard::Call(call) => {
                    if let Some(refusal) = calls.start(call) {
                        self.running.say(&refusal).await.map_err(broken)?;
                    }
                    continue;
                }
                Heard::Finished(outcome) => {
                    return outcome.map_err(|trouble| trouble.explain(name()));
                }
                Heard::Answer { id, result: None } if id == asked => {
                    return Err(refused("take the question"));
                }
                Heard::NotIsolated => return Err(not_isolated()),
                Heard::NewText if spoke => "\n\n".to_owned(),
                Heard::Text(text) => {
                    spoke = true;
                    text
                }
                Heard::Answer { .. } | Heard::NewText | Heard::Nothing => continue,
            };
            // Nobody listens any more, so there is nobody to answer.
            if events.send(ProviderEvent::Text(text)).await.is_err() {
                return Err(failed("The conversation has ended."));
            }
        }
    }
}

impl Codex {
    #[must_use]
    pub fn new(surroundings: Arc<Surroundings>) -> Self {
        Self {
            surroundings,
            installation: Installation::new(&defaults().agents.codex),
            models: RwLock::default(),
        }
    }

    /// Looks in these folders only. For tests, which bring their own program.
    #[must_use]
    pub fn in_folders(mut self, folders: Vec<PathBuf>) -> Self {
        self.installation.folders = folders;
        self
    }

    fn open(&self, program: &Path, folder: &Path) -> Result<Session, ServiceError> {
        let arguments = vec![OsString::from("app-server")];
        let launch = self.installation.launch(program, folder, arguments);
        let running = launch.start().map_err(|error| {
            tracing::warn!(%error, "Codex did not start");
            failed(format!("{} could not be started.", name()))
        })?;
        Ok(Session {
            running,
            requests: 0,
        })
    }

    fn models(&self) -> Vec<String> {
        self.models
            .read()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    async fn status(&self) -> ProviderStatus {
        if let Err(status) = self.installation.installed() {
            return status;
        }
        let folder = match self.surroundings.folder() {
            Ok(folder) => folder,
            Err(reason) => return ProviderStatus::Unavailable { reason },
        };
        let found = match self.installation.look(folder).await {
            Ok(found) => found,
            Err(status) => return status,
        };
        let Ok(mut session) = self.open(&found.program, folder) else {
            return self.installation.unclear("whether you are signed in");
        };
        let limit = Duration::from_millis(defaults().agents.probe_timeout_ms);
        let signed_in = tokio::time::timeout(limit, async {
            session.greet().await?;
            let params = json!({ "refreshToken": false });
            session
                .ask::<SignIn>("account/read", params, "say whether you are signed in")
                .await
        })
        .await;
        let status = match signed_in {
            Ok(Ok(sign_in)) if sign_in.requires_openai_auth && sign_in.account.is_none() => {
                ProviderStatus::NotAuthenticated {
                    version: found.version,
                }
            }
            Ok(Ok(_)) => ProviderStatus::Ready {
                version: found.version,
            },
            _ => self.installation.unclear("whether you are signed in"),
        };
        if matches!(status, ProviderStatus::Ready { .. }) {
            // It can answer without a list, with the model it would choose itself.
            let list = session.ask::<Models>("model/list", json!({}), "list its models");
            let listed = tokio::time::timeout(limit, list).await;
            let models = listed.ok().and_then(Result::ok).map(in_order);
            *self.models.write().unwrap_or_else(PoisonError::into_inner) =
                models.unwrap_or_default();
        }
        session.running.finish().await;
        status
    }
}

/// The names, with the one Codex would choose first.
fn in_order(mut models: Models) -> Vec<String> {
    models.data.sort_by_key(|model| !model.is_default);
    models.data.into_iter().map(|model| model.model).collect()
}

#[async_trait]
impl AgentProvider for Codex {
    fn at_start(&self) -> Option<Provider> {
        Some(
            self.installation
                .described(ProviderStatus::Checking, self.models()),
        )
    }

    fn program_choice(&self) -> Option<&ProgramChoice> {
        self.installation.choice()
    }

    async fn discover(&self) -> Provider {
        let status = self.status().await;
        self.installation.described(status, self.models())
    }

    async fn prompt(
        &self,
        prompt: Prompt,
        tools: Arc<dyn ToolHost>,
        events: mpsc::Sender<ProviderEvent>,
        mut stop: watch::Receiver<bool>,
    ) -> Result<TurnOutcome, ServiceError> {
        let folder = self
            .surroundings
            .folder()
            .map_err(|reason| ServiceError::new(ErrorCode::ProviderUnavailable, reason))?;
        // Only a name from the list, so a caller cannot pass anything else to the program.
        let models = self.models();
        let model = prompt.model.clone().filter(|model| models.contains(model));
        let mut session = self.open(&self.installation.program()?, folder)?;
        let mut calls = Calls::new(tools);
        let limit = Duration::from_millis(defaults().agents.start_timeout_ms);
        let end = tokio::select! {
            // A service that has gone away counts as a stop.
            _ = stop.wait_for(|stopped| *stopped) => Ok(TurnOutcome::Stopped),
            result = async {
                let thread = tokio::time::timeout(limit, session.begin(&prompt, model))
                    .await
                    .map_err(|_| failed(format!("{} did not start in time.", name())))??;
                session.converse(&prompt, &thread, &mut calls, &events).await
            } => result.map(|()| TurnOutcome::Completed),
        };
        // The calls go first, so nothing is read while the program takes its time to leave.
        calls.end().await;
        if matches!(end, Ok(TurnOutcome::Completed)) {
            session.running.finish().await;
        } else {
            session.running.end().await;
        }
        end
    }

    /// Nothing runs between answers, and an answer in progress is stopped by its turn.
    async fn shutdown(&self) {}
}

#[cfg(all(test, unix))]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests;
