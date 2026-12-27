//! Codex, through `codex app-server`, its documented interface for other apps.
//!
//! Codex calls Mirno's tools over the same pipe it speaks through. It therefore needs no key, and
//! what it says and what it does arrive in order.

mod calls;
mod wire;

use super::{
    LiveProgram, Surroundings, briefing,
    installation::{Installation, ModelChoice},
    process::Running,
    session::{Speech, conclude, say, until_stopped},
    trouble::failed,
    unavailable,
};
use crate::{Prompt, ProviderEvent, ToolHost};
use async_trait::async_trait;
use calls::Calls;
use mirno_contracts::{
    ErrorCode, ProviderModel, ProviderStatus, ServiceError, TurnOutcome, defaults, tool_definitions,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::{mpsc, watch};
use wire::Heard;

pub struct Codex {
    surroundings: Arc<Surroundings>,
    /// Its models are what Codex listed when Mirno last looked. The first one is its own choice.
    installation: Installation,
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
    display_name: String,
    #[serde(default)]
    description: String,
    is_default: bool,
    #[serde(default)]
    supported_reasoning_efforts: Vec<Effort>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Effort {
    reasoning_effort: String,
}

impl From<Model> for ProviderModel {
    fn from(model: Model) -> Self {
        let efforts = model.supported_reasoning_efforts.into_iter();
        Self {
            id: model.model,
            name: model.display_name,
            description: Some(model.description).filter(|text| !text.is_empty()),
            efforts: efforts.map(|effort| effort.reasoning_effort).collect(),
        }
    }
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
        (thread, effort): (&str, Option<String>),
        calls: &mut Calls,
        events: &mpsc::Sender<ProviderEvent>,
    ) -> Result<(), ServiceError> {
        let question = json!({
            "threadId": thread,
            "input": [{ "type": "text", "text": briefing::message(prompt) }],
            // Without one, the choice is that of Codex.
            "effort": effort,
        });
        let asked = self.request("turn/start", question).await?;
        let mut speech = Speech::default();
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
                Heard::NewText => match speech.paragraph() {
                    Some(text) => text,
                    None => continue,
                },
                Heard::Text(text) => speech.text(text),
                Heard::Answer { .. } | Heard::Nothing => continue,
            };
            say(events, text).await?;
        }
    }
}

impl Codex {
    #[must_use]
    pub fn new(surroundings: Arc<Surroundings>) -> Self {
        Self {
            surroundings,
            installation: Installation::new(&defaults().agents.codex),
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
}

/// The models, with the one Codex would choose first.
fn in_order(mut models: Models) -> Vec<ProviderModel> {
    models.data.sort_by_key(|model| !model.is_default);
    models.data.into_iter().map(ProviderModel::from).collect()
}

#[async_trait]
impl LiveProgram for Codex {
    fn installation(&self) -> &Installation {
        &self.installation
    }

    async fn status(&self) -> ProviderStatus {
        let folder = self.surroundings.folder();
        let (found, folder) = match self.installation.probe(folder).await {
            Ok(probed) => probed,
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
            self.installation.set_models(models.unwrap_or_default());
        }
        session.running.finish().await;
        status
    }

    async fn answer(
        &self,
        prompt: Prompt,
        model: ModelChoice,
        tools: Arc<dyn ToolHost>,
        events: mpsc::Sender<ProviderEvent>,
        stop: watch::Receiver<bool>,
    ) -> Result<TurnOutcome, ServiceError> {
        let folder = self.surroundings.folder().map_err(unavailable)?;
        let mut session = self.open(&self.installation.program()?, folder)?;
        let mut calls = Calls::new(tools);
        let limit = Duration::from_millis(defaults().agents.start_timeout_ms);
        let end = until_stopped(stop, async {
            let thread = tokio::time::timeout(limit, session.begin(&prompt, model.id))
                .await
                .map_err(|_| failed(format!("{} did not start in time.", name())))??;
            session
                .converse(&prompt, (&thread, model.effort), &mut calls, &events)
                .await
                .map(Ok)
        })
        .await;
        // The calls go first, so nothing is read while the program takes its time to leave.
        calls.end().await;
        conclude(end, session.running).await
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests;
