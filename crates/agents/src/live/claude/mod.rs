//! Claude Code, through its documented print mode with JSON lines in both directions.

mod stream;

use super::{
    Surroundings, briefing,
    gate::Gate,
    installation::Installation,
    process::Running,
    session::{Speech, conclude, say, until_stopped},
    trouble::failed,
};
use crate::{AgentProvider, ProgramChoice, Prompt, ProviderEvent, ToolHost};
use async_trait::async_trait;
use mirno_contracts::{ErrorCode, Provider, ProviderStatus, ServiceError, TurnOutcome, defaults};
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

fn unverified() -> ServiceError {
    failed("Claude Code answered before it said which tools it has.")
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
            Ok(Ok(SignIn { logged_in: true })) => ProviderStatus::Ready { version },
            Ok(Ok(SignIn { logged_in: false })) => ProviderStatus::NotAuthenticated { version },
            _ => self.installation.unclear("whether you are signed in"),
        }
    }

    /// Everything that makes the session Mirno's: no tools of its own, no settings, servers or
    /// skills of the person, nothing saved, and no question that nobody would answer.
    fn arguments(&self, prompt: &Prompt, model: Option<&str>) -> Vec<OsString> {
        let servers = json!({ "mcpServers": { server(): {
            "type": "stdio",
            "command": self.surroundings.gateway.tool_server(),
            "args": [],
            "timeout": tool_timeout_ms(),
        }}});
        let mut arguments: Vec<OsString> = [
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
        .to_vec();
        arguments.extend([
            "--mcp-config".into(),
            servers.to_string().into(),
            "--allowed-tools".into(),
            format!("{}*", tool_prefix()).into(),
            "--system-prompt".into(),
            briefing::instructions(prompt).into(),
        ]);
        if let Some(model) = model {
            arguments.extend(["--model".into(), model.into()]);
        }
        arguments
    }

    fn start(
        &self,
        prompt: &Prompt,
        model: Option<&str>,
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
            failed("Claude Code could not be started.")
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
            .map_err(|_| failed("Claude Code did not start in time."))?
    };
    heard.map_err(broken)
}

fn broken(error: std::io::Error) -> ServiceError {
    tracing::warn!(%error, "the link to Claude Code broke");
    failed("Claude Code stopped unexpectedly.")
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
                return Ok(
                    outcome.map_err(|trouble| trouble.explain(&defaults().agents.claude_code.name))
                );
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
    Err(failed("Claude Code stopped before it was done."))
}

#[async_trait]
impl AgentProvider for ClaudeCode {
    fn at_start(&self) -> Option<Provider> {
        Some(self.installation.described(ProviderStatus::Checking))
    }

    fn program_choice(&self) -> Option<&ProgramChoice> {
        self.installation.choice()
    }

    async fn discover(&self) -> Provider {
        self.installation.described(self.status().await)
    }

    async fn prompt(
        &self,
        prompt: Prompt,
        tools: Arc<dyn ToolHost>,
        events: mpsc::Sender<ProviderEvent>,
        stop: watch::Receiver<bool>,
    ) -> Result<TurnOutcome, ServiceError> {
        let (link, folder) = self
            .surroundings
            .ready()
            .map_err(|reason| ServiceError::new(ErrorCode::ProviderUnavailable, reason))?;
        let model = self.installation.model_for(prompt.model.as_ref())?;
        let patience = Duration::from_millis(defaults().agents.announce_wait_ms);
        let gate = Arc::new(Gate::new(tools, patience));
        let pass = link.admit(gate.clone());
        let mut running = self.start(&prompt, model.as_deref(), folder, &pass)?;
        let end = until_stopped(stop, converse(&mut running, &prompt, &gate, &events)).await;
        // The key goes first, so nothing is read while the program takes its time to leave.
        pass.end().await;
        conclude(end, running).await
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests;
