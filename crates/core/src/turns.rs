//! Agent turns: one at a time per thread, with parts persisted as they arrive.

use crate::{
    Service,
    restricted::Lookup,
    service::WorkGuard,
    util::{
        Guard, internal, invalid, not_found, quote, stamp, store_error, title_from_prompt,
        untrusted,
    },
};
use mirno_agents::{AgentProvider, Prompt, ProviderEvent};
use mirno_contracts::{
    AccessDecision, AccessRequestId, Actor, AgentEvent, ArtifactId, ConnectionId, ErrorCode,
    GrantAction, Message, MessageId, MessagePart, MessageRole, NextAction, ProviderStatus,
    ServiceError, ServiceEvent, TableRef, ThreadId, ToolActivity, ToolState, TurnId, TurnOutcome,
};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{mpsc, watch};

/// How many characters of the first prompt become the thread title.
const TITLE_CHARS: usize = 60;
const NEW_THREAD_TITLE: &str = "New thread";
const PROVIDER_EVENT_BUFFER: usize = 64;

pub(crate) struct TurnCtx {
    pub turn_id: TurnId,
    pub thread_id: ThreadId,
    pub message_id: MessageId,
    pub provider_id: String,
    pub stop: watch::Sender<bool>,
    pub parts: Mutex<Vec<MessagePart>>,
}

impl TurnCtx {
    pub(crate) fn stopped(&self) -> bool {
        *self.stop.borrow()
    }
}

impl Service {
    async fn persist_parts(&self, turn: &TurnCtx) {
        let parts = turn.parts.guard().clone();
        let id = turn.message_id.clone();
        if let Err(error) = self
            .store
            .call(move |db| db.set_message_parts(&id, &parts))
            .await
        {
            tracing::warn!(error = %error, "message parts could not be stored");
        }
    }

    async fn agent_event(&self, event: AgentEvent) {
        self.hub.broadcast(ServiceEvent::Agent { event }).await;
    }

    pub(crate) async fn push_part(&self, turn: &TurnCtx, part: MessagePart) {
        turn.parts.guard().push(part.clone());
        self.persist_parts(turn).await;
        self.agent_event(AgentEvent::Part {
            turn_id: turn.turn_id.clone(),
            thread_id: turn.thread_id.clone(),
            message_id: turn.message_id.clone(),
            part,
        })
        .await;
    }

    /// Adds or replaces the tool part with the same call id.
    pub(crate) async fn upsert_tool(&self, turn: &TurnCtx, activity: ToolActivity) {
        {
            let mut parts = turn.parts.guard();
            let existing = parts.iter_mut().find(
                |p| matches!(p, MessagePart::Tool { activity: a } if a.call_id == activity.call_id),
            );
            match existing {
                Some(part) => {
                    *part = MessagePart::Tool {
                        activity: activity.clone(),
                    }
                }
                None => parts.push(MessagePart::Tool {
                    activity: activity.clone(),
                }),
            }
        }
        self.persist_parts(turn).await;
        self.agent_event(AgentEvent::Tool {
            turn_id: turn.turn_id.clone(),
            thread_id: turn.thread_id.clone(),
            message_id: turn.message_id.clone(),
            activity,
        })
        .await;
    }

    pub(crate) async fn set_access_decision(
        &self,
        turn: &TurnCtx,
        request: &AccessRequestId,
        decision: AccessDecision,
    ) {
        {
            let mut parts = turn.parts.guard();
            for part in parts.iter_mut() {
                if let MessagePart::Access {
                    request: r,
                    decision: d,
                } = part
                    && &r.id == request
                {
                    *d = decision;
                }
            }
        }
        self.persist_parts(turn).await;
    }

    fn append_text(turn: &TurnCtx, text: &str) {
        let mut parts = turn.parts.guard();
        match parts.last_mut() {
            Some(MessagePart::Text { text: existing }) => existing.push_str(text),
            _ => parts.push(MessagePart::Text {
                text: text.to_owned(),
            }),
        }
    }

    pub(crate) async fn send_prompt(
        self: &Arc<Self>,
        thread_id: &ThreadId,
        connection_id: &ConnectionId,
        provider_id: &str,
        model: Option<String>,
        text: &str,
        attachments: &[ArtifactId],
    ) -> Result<Message, ServiceError> {
        self.ensure_open()?;
        let text = text.trim();
        if text.is_empty() {
            return Err(invalid("Write a question first."));
        }
        let id = thread_id.clone();
        let thread = self
            .store
            .call(move |db| db.get_thread(&id))
            .await
            .map_err(store_error)?
            .ok_or_else(|| not_found("thread"))?;
        let rt = self.runtime(connection_id)?;
        if rt.seed.project_id != thread.project_id {
            return Err(invalid("That connection belongs to a different project."));
        }
        let index = self
            .provider_infos()
            .iter()
            .position(|p| p.id == provider_id)
            .ok_or_else(|| not_found("provider"))?;
        let info = self.provider_infos().swap_remove(index);
        if !matches!(info.status, ProviderStatus::Ready { .. }) {
            return Err(ServiceError::new(
                ErrorCode::ProviderUnavailable,
                format!("{} is not ready to use.", info.name),
            )
            .with_action(NextAction::OpenProviderSetup));
        }
        let provider: Arc<dyn AgentProvider> = Arc::clone(&self.providers[index]);

        let turn_id = TurnId::generate();
        let message_id = MessageId::generate();
        let (stop, _) = watch::channel(false);
        let turn = Arc::new(TurnCtx {
            turn_id: turn_id.clone(),
            thread_id: thread_id.clone(),
            message_id: message_id.clone(),
            provider_id: provider_id.to_owned(),
            stop,
            parts: Mutex::new(Vec::new()),
        });
        {
            let mut turns = self.turns.guard();
            if turns.contains_key(thread_id) {
                return Err(ServiceError::new(
                    ErrorCode::Busy,
                    "The agent is still answering. Stop it or wait for it to finish.",
                ));
            }
            turns.insert(thread_id.clone(), Arc::clone(&turn));
        }
        let setup = self
            .prepare_turn(&thread, &rt, &info.name, text, attachments, &turn)
            .await;
        let (user_message, context) = match setup {
            Ok(done) => done,
            Err(error) => {
                self.turns.guard().remove(thread_id);
                return Err(error);
            }
        };

        let prompt = Prompt {
            thread_id: thread_id.clone(),
            text: text.to_owned(),
            model,
            connection: rt.view(),
            context,
            now: self.agent_clock.now(),
        };
        let guard = WorkGuard::new(self);
        let service = Arc::clone(self);
        tokio::spawn(async move {
            let _guard = guard;
            service.run_turn(turn, provider, prompt).await;
        });
        Ok(user_message)
    }

    /// Stores both messages and returns the user's message and the reviewed context lines.
    async fn prepare_turn(
        self: &Arc<Self>,
        thread: &mirno_contracts::ThreadSummary,
        rt: &Arc<crate::runtime::ConnRuntime>,
        author: &str,
        text: &str,
        attachments: &[ArtifactId],
        turn: &Arc<TurnCtx>,
    ) -> Result<(Message, Vec<String>), ServiceError> {
        let mut context = Vec::new();
        let actor = Actor::Agent {
            provider_id: turn.provider_id.clone(),
            thread_id: turn.thread_id.clone(),
        };
        for id in attachments {
            let artifact = self.load_artifact(id).await?;
            if artifact.target.project_id != rt.seed.project_id {
                return Err(ServiceError::new(
                    ErrorCode::PermissionDenied,
                    "A tab from another project cannot be attached to this conversation.",
                ));
            }
            // Everything below follows the attached tab's own connection, not the current one.
            let own = self.runtime(&artifact.target.connection_id)?;
            let last = artifact.versions.iter().rfind(|v| v.result.is_some());
            let columns = match last {
                None => "none".to_owned(),
                Some(version)
                    if self.actor_provider(&actor).0
                        && !self.may_share_columns(&actor, &own, &version.sql).await? =>
                {
                    "not shared with this provider".to_owned()
                }
                Some(version) => {
                    let names: Vec<&str> = version
                        .result
                        .iter()
                        .flat_map(|summary| &summary.columns)
                        .map(|c| c.name.as_str())
                        .filter(|name| !self.is_restricted_name(&own, name))
                        .collect();
                    if names.is_empty() {
                        "none".to_owned()
                    } else {
                        untrusted(&serde_json::to_string(&names).unwrap_or_default())
                    }
                }
            };
            context.push(format!(
                "Attached tab {}. Last result columns: {columns}. Row values are not included.",
                quote(&artifact.title)
            ));
        }
        let now = stamp(self.clock.now());
        let user_message = Message {
            id: MessageId::generate(),
            thread_id: thread.id.clone(),
            role: MessageRole::User,
            author: None,
            target: rt.target(),
            parts: vec![MessagePart::Text {
                text: text.to_owned(),
            }],
            created_at: now.clone(),
        };
        let agent_message = Message {
            id: turn.message_id.clone(),
            thread_id: thread.id.clone(),
            role: MessageRole::Agent,
            author: Some(author.to_owned()),
            target: rt.target(),
            parts: Vec::new(),
            created_at: now.clone(),
        };
        let (thread_id, title) = (thread.id.clone(), title_from_prompt(text, TITLE_CHARS));
        let (user, agent) = (user_message.clone(), agent_message);
        let default_title = thread.title == NEW_THREAD_TITLE || thread.title.is_empty();
        let updated = self
            .store
            .call(move |db| {
                let first = db.list_messages(&thread_id)?.is_empty();
                db.insert_message(&user)?;
                db.insert_message(&agent)?;
                if first && default_title && !title.is_empty() {
                    db.update_thread(&thread_id, Some(&title), None, &now)?;
                } else {
                    db.touch_thread(&thread_id, &now)?;
                }
                db.get_thread(&thread_id)
            })
            .await
            .map_err(store_error)?;
        if let Some(summary) = updated {
            self.hub
                .broadcast(ServiceEvent::Thread { thread: summary })
                .await;
        }
        Ok((user_message, context))
    }

    /// Whether a provider that leaves the device may be told the column names `sql` produced. Its
    /// grants must already cover every table and column the statement reads. Anything Mirno cannot
    /// trace is withheld, and nobody is asked: attaching a tab never widens a grant.
    async fn may_share_columns(
        &self,
        actor: &Actor,
        rt: &Arc<crate::runtime::ConnRuntime>,
        sql: &str,
    ) -> Result<bool, ServiceError> {
        let Ok(statement) = mirno_policy::classify_read(rt.seed.dialect, sql) else {
            return Ok(false);
        };
        let tables: Vec<TableRef> = self
            .lookup_tables(rt, &statement.tables)
            .await?
            .into_iter()
            .filter_map(|lookup| match lookup {
                Lookup::Found(table) => Some(table),
                Lookup::Missing(_) | Lookup::Ambiguous(_) => None,
            })
            .collect();
        if tables.is_empty() || tables.len() != statement.tables.len() {
            return Ok(false);
        }
        let checked = match self.check_restricted(rt, &tables, &statement.columns).await {
            Ok(()) => {
                self.check_grants(
                    actor,
                    rt,
                    &[GrantAction::ReadMetadata, GrantAction::ShareWithProvider],
                    &tables,
                    &statement.columns,
                )
                .await
            }
            Err(error) => Err(error),
        };
        match checked {
            Ok(granted) => Ok(granted.is_ok()),
            Err(error) if error.code == ErrorCode::PermissionDenied => Ok(false),
            Err(error) => Err(error),
        }
    }

    fn is_restricted_name(&self, rt: &crate::runtime::ConnRuntime, column: &str) -> bool {
        let column = column.to_lowercase();
        rt.restricted.iter().any(|(_, c)| *c == column)
    }

    async fn run_turn(
        self: &Arc<Self>,
        turn: Arc<TurnCtx>,
        provider: Arc<dyn AgentProvider>,
        prompt: Prompt,
    ) {
        let actor = Actor::Agent {
            provider_id: turn.provider_id.clone(),
            thread_id: turn.thread_id.clone(),
        };
        self.agent_event(AgentEvent::TurnStarted {
            turn_id: turn.turn_id.clone(),
            thread_id: turn.thread_id.clone(),
            message_id: turn.message_id.clone(),
            provider_id: turn.provider_id.clone(),
        })
        .await;

        let (events_tx, mut events_rx) = mpsc::channel(PROVIDER_EVENT_BUFFER);
        let host = self.tool_host(actor);
        let stop_rx = turn.stop.subscribe();
        let mut task =
            tokio::spawn(async move { provider.prompt(prompt, host, events_tx, stop_rx).await });
        let grace = Duration::from_millis(self.limits.metadata.timeout_ms);
        let mut stop_watch = turn.stop.subscribe();
        let mut abandon_at: Option<tokio::time::Instant> = None;

        let joined = loop {
            tokio::select! {
                event = events_rx.recv() => match event {
                    Some(ProviderEvent::Text(text)) => {
                        Self::append_text(&turn, &text);
                        self.agent_event(AgentEvent::TextDelta {
                            turn_id: turn.turn_id.clone(),
                            thread_id: turn.thread_id.clone(),
                            message_id: turn.message_id.clone(),
                            text,
                        })
                        .await;
                    }
                    Some(ProviderEvent::Notice(text)) => {
                        self.push_part(&turn, MessagePart::Notice { text }).await;
                    }
                    None => break (&mut task).await,
                },
                () = async { let _ = stop_watch.wait_for(|s| *s).await; }, if abandon_at.is_none() => {
                    abandon_at = Some(tokio::time::Instant::now() + grace);
                }
                () = async {
                    match abandon_at {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => {
                    task.abort();
                    break (&mut task).await;
                }
            }
        };

        let stopped = turn.stopped();
        let (outcome, error) = match joined {
            _ if stopped => (TurnOutcome::Stopped, None),
            Ok(Ok(outcome)) => (outcome, None),
            Ok(Err(error)) => (TurnOutcome::Failed, Some(error)),
            Err(join) => {
                tracing::error!(panicked = join.is_panic(), "provider task ended abnormally");
                (
                    TurnOutcome::Failed,
                    Some(internal("provider", &"provider task ended abnormally")),
                )
            }
        };
        {
            let mut parts = turn.parts.guard();
            for part in parts.iter_mut() {
                if let MessagePart::Tool { activity } = part
                    && activity.state == ToolState::Running
                {
                    activity.state = ToolState::Cancelled;
                }
            }
            if let Some(error) = &error {
                parts.push(MessagePart::Notice {
                    text: error.message.clone(),
                });
            }
        }
        self.persist_parts(&turn).await;
        let id = turn.thread_id.clone();
        let now = stamp(self.clock.now());
        let _ = self.store.call(move |db| db.touch_thread(&id, &now)).await;
        self.turns.guard().remove(&turn.thread_id);
        self.agent_event(AgentEvent::TurnFinished {
            turn_id: turn.turn_id.clone(),
            thread_id: turn.thread_id.clone(),
            message_id: turn.message_id.clone(),
            outcome,
            error,
        })
        .await;
    }

    pub(crate) fn stop_turn(&self, thread: &ThreadId) {
        let turn = self.turns.guard().get(thread).cloned();
        if let Some(turn) = turn {
            let _ = turn.stop.send(true);
            self.cancel_queries_for_thread(thread);
        }
    }

    pub(crate) fn stop_everything(&self) {
        let turns: Vec<_> = self.turns.guard().values().cloned().collect();
        for turn in turns {
            let _ = turn.stop.send(true);
        }
        for query in self.queries.guard().values() {
            let _ = query
                .cancel
                .send(Some(crate::query::CancelReason::Shutdown));
        }
        let ids: Vec<_> = self.pending_access.guard().keys().cloned().collect();
        for id in ids {
            self.deny_pending(&id, "Mirno is closing.");
        }
    }
}
