//! Claude Code, through its documented print mode with JSON lines in both directions.

mod models;
mod stream;

use super::{
    LiveProgram, Surroundings, briefing,
    gate::Gate,
    installation::{Found, Installation, ModelChoice},
    process::Running,
    session::{Speech, conclude, say, until_stopped},
    trouble::failed,
    unavailable,
};
use crate::{Prompt, ProviderEvent, ToolHost};
use async_trait::async_trait;
use mirno_contracts::{ProviderModel, ProviderStatus, ServiceError, TurnOutcome, defaults};
use mirno_link::{KEY_VARIABLE, Pass, SOCKET_VARIABLE};
use serde::Deserialize;
use serde_json::json;
use std::{
    ffi::OsString,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use stream::{Heard, server, tool_prefix};
use tokio::{
    sync::{mpsc, watch},
    time::Instant,
};

pub struct ClaudeCode {
    surroundings: Arc<Surroundings>,
    installation: Installation,
}

/// Only the one field that is needed. The answer also holds a name and an address.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SignIn {
    logged_in: bool,
}

fn name() -> &'static str {
    &defaults().agents.claude_code.name
}

fn unverified() -> ServiceError {
    failed(format!(
        "{} answered before it said which tools it has.",
        name()
    ))
}

/// How long one tool call may take: a person may have to allow it, and then it runs. Questions
/// are asked one after the other, so a call can wait behind those of all the others.
fn tool_timeout_ms() -> u64 {
    let (grants, limits) = (&defaults().grants, &defaults().limits);
    let calls = u64::try_from(defaults().link.calls_per_connection_max).unwrap_or(u64::MAX);
    let asking = grants
        .access_request_timeout_seconds
        .saturating_mul(1000)
        .saturating_mul(calls);
    asking
        .saturating_add(limits.agent.timeout_ms)
        .saturating_add(limits.metadata.timeout_ms.saturating_mul(2))
}

/// Everything that makes a session Mirno's: no tools of its own, no settings, servers or skills of
/// the person, nothing saved, and no question that nobody would answer.
fn bare_session() -> Vec<OsString> {
    [
        "--print",
        "--input-format",
        "stream-json",
        "--output-format",
        "stream-json",
        "--include-partial-messages",
        "--verbose",
        "--tools",
        "",
        "--restricted",
        "--strict-mcp-config",
        "--disable-slash-commands",
        "--no-session-persistence",
        "--permission-mode",
        "dontAsk",
    ]
    .map(OsString::from)
    .to_vec()
}

impl ClaudeCode {
    #[must_use]
    pub fn new(surroundings: Arc<Surroundings>) -> Self {
        Self {
            surroundings,
            installation: Installation::new(&defaults().agents.claude_code),
        }
    }

    /// Looks in these folders only. For tests, which bring their own program.
    #[must_use]
    pub fn in_folders(mut self, folders: Vec<PathBuf>) -> Self {
        self.installation.folders = folders;
        self
    }

    /// Asks which models there are. It can answer without a list, with the model it would choose
    /// itself, so there is no error.
    async fn list_models(&self, found: &Found, folder: &Path) -> Vec<ProviderModel> {
        let launch = self
            .installation
            .launch(&found.program, folder, bare_session());
        let printed = launch.ask_with(&models::question()).await;
        let models = printed.map(|text| models::read(&text)).unwrap_or_default();
        if models.is_empty() {
            tracing::warn!("Claude Code did not list its models");
        }
        models
    }

    fn arguments(&self, prompt: &Prompt, model: &ModelChoice) -> Vec<OsString> {
        let servers = json!({ "mcpServers": { server(): {
            "type": "stdio",
            "command": self.surroundings.gateway.tool_server(),
            "args": [],
            "timeout": tool_timeout_ms(),
        }}});
        let mut arguments = bare_session();
        arguments.extend([
            "--mcp-config".into(),
            servers.to_string().into(),
            "--allowed-tools".into(),
            format!("{}*", tool_prefix()).into(),
            "--system-prompt".into(),
            briefing::instructions(prompt).into(),
        ]);
        let chosen = [("--model", &model.id), ("--effort", &model.effort)];
        for (flag, value) in chosen {
            if let Some(value) = value {
                arguments.extend([flag.into(), value.into()]);
            }
        }
        arguments
    }

    fn start(
        &self,
        prompt: &Prompt,
        model: &ModelChoice,
        folder: &Path,
        pass: &Pass,
    ) -> Result<Running, ServiceError> {
        let program = self.installation.program()?;
        let arguments = self.arguments(prompt, model);
        let mut launch = self.installation.launch(&program, folder, arguments);
        launch.variables = vec![
            (SOCKET_VARIABLE, pass.socket().into()),
            (KEY_VARIABLE, pass.key().into()),
        ];
        let running = launch.start().map_err(|error| {
            tracing::warn!(%error, "Claude Code did not start");
            failed(format!("{} could not be started.", name()))
        })?;
        if let Some(group) = running.group() {
            pass.hand_to(group);
        }
        Ok(running)
    }
}

/// The next line. A session has to show what it can do before `deadline`, which counts from the
/// start of the whole session, as it does for every agent. After that it may be waiting for a
/// person, who can stop it.
async fn next_line(
    running: &mut Running,
    gate: &Gate,
    deadline: Instant,
) -> Result<Option<String>, ServiceError> {
    let heard = if gate.is_trusted() {
        running.hear().await
    } else {
        tokio::time::timeout_at(deadline, running.hear())
            .await
            .map_err(|_| failed(format!("{} did not start in time.", name())))?
    };
    heard.map_err(broken)
}

fn broken(error: std::io::Error) -> ServiceError {
    tracing::warn!(%error, "the link to Claude Code broke");
    failed(format!("{} stopped unexpectedly.", name()))
}

/// Asks the question and passes the answer on until the program is done or a person stops it.
async fn converse(
    running: &mut Running,
    prompt: &Prompt,
    gate: &Gate,
    events: &mpsc::Sender<ProviderEvent>,
) -> Result<Result<(), ServiceError>, ServiceError> {
    let question = json!({
        "type": "user",
        "message": { "role": "user", "content": [{ "type": "text", "text": briefing::message(prompt) }] },
        "parent_tool_use_id": null,
    });
    running.say(&question.to_string()).await.map_err(broken)?;
    let deadline = Instant::now() + Duration::from_millis(defaults().agents.start_timeout_ms);
    let mut speech = Speech::default();
    while let Some(line) = next_line(running, gate, deadline).await? {
        let text = match stream::read(&line) {
            Heard::Ready => {
                gate.trust();
                continue;
            }
            Heard::NotIsolated(error) => return Err(error),
            Heard::Finished(outcome) => {
                return Ok(outcome.map_err(|trouble| trouble.explain(name())));
            }
            Heard::ToolAnnounced if gate.is_trusted() => {
                gate.announce();
                continue;
            }
            Heard::NewText => match speech.paragraph() {
                Some(text) => text,
                None => continue,
            },
            Heard::Text(text) => speech.text(text),
            Heard::ToolAnnounced => return Err(unverified()),
            Heard::Nothing => continue,
        };
        if !gate.is_trusted() {
            return Err(unverified());
        }
        say(events, text).await?;
    }
    Err(failed(format!("{} stopped before it was done.", name())))
}

#[async_trait]
impl LiveProgram for ClaudeCode {
    fn installation(&self) -> &Installation {
        &self.installation
    }

    async fn status(&self) -> ProviderStatus {
        let ready = self.surroundings.ready().map(|(_, folder)| folder);
        let (found, folder) = match self.installation.probe(ready).await {
            Ok(probed) => probed,
            Err(status) => return status,
        };
        let arguments = ["auth", "status", "--json"].map(OsString::from).to_vec();
        let asking = self
            .installation
            .launch(&found.program, folder, arguments)
            .ask();
        let version = found.version.clone();
        match asking
            .await
            .map(|text| serde_json::from_str::<SignIn>(&text))
        {
            Ok(Ok(SignIn { logged_in: true })) => {
                let models = self.list_models(&found, folder).await;
                self.installation.set_models(models);
                ProviderStatus::Ready { version }
            }
            Ok(Ok(SignIn { logged_in: false })) => ProviderStatus::NotAuthenticated { version },
            _ => self.installation.unclear("whether you are signed in"),
        }
    }

    async fn answer(
        &self,
        prompt: Prompt,
        model: ModelChoice,
        tools: Arc<dyn ToolHost>,
        events: mpsc::Sender<ProviderEvent>,
        stop: watch::Receiver<bool>,
    ) -> Result<TurnOutcome, ServiceError> {
        let (link, folder) = self.surroundings.ready().map_err(unavailable)?;
        let patience = Duration::from_millis(defaults().agents.announce_wait_ms);
        let gate = Arc::new(Gate::new(tools, patience));
        let pass = link.admit(gate.clone());
        let mut running = self.start(&prompt, &model, folder, &pass)?;
        let end = until_stopped(stop, converse(&mut running, &prompt, &gate, &events)).await;
        // The key goes first, so nothing is read while the program takes its time to leave.
        pass.end().await;
        conclude(end, running).await
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests;
