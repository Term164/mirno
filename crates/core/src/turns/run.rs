//! One agent turn, from its start to the moment nothing of it can still arrive.

use crate::{
    Service,
    state::TurnCtx,
    util::{internal, stamp},
};
use async_trait::async_trait;
use mirno_agents::{AgentProvider, Prompt, ProviderEvent, ToolHost};
use mirno_contracts::{
    AccessDecision, AgentEvent, ErrorCode, Message, MessagePart, ServiceError, ToolCall,
    ToolOutput, ToolState, TurnOutcome,
};
use std::{sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, oneshot},
    task::JoinError,
};

/// How the turn ended. A person who stopped it is not told about errors that came of stopping.
fn outcome_of(
    joined: Result<Result<TurnOutcome, ServiceError>, JoinError>,
    stopped: bool,
) -> (TurnOutcome, Option<ServiceError>) {
    match joined {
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
    }
}

/// A program that changed how it talks to Mirno can end well and say nothing Mirno understands.
/// That must not look like an answer.
fn without_answer(parts: &[MessagePart]) -> Option<ServiceError> {
    let is_empty =
        |part: &MessagePart| matches!(part, MessagePart::Text { text } if text.trim().is_empty());
    parts.iter().all(is_empty).then(|| {
        ServiceError::new(
            ErrorCode::ProviderUnavailable,
            "The agent ended without an answer. Ask again. If it keeps happening, update the agent or Mirno.",
        )
    })
}

/// The tools of one turn. What an agent says comes through a queue and its tool calls do not, so
/// a call first waits until everything said before it is in the message.
struct TurnTools {
    tools: Arc<dyn ToolHost>,
    settle: mpsc::Sender<oneshot::Sender<()>>,
}

#[async_trait]
impl ToolHost for TurnTools {
    async fn call(&self, call: ToolCall) -> Result<ToolOutput, ServiceError> {
        let (done, settled) = oneshot::channel();
        if self.settle.send(done).await.is_ok() {
            let _ = settled.await;
        }
        self.tools.call(call).await
    }
}

impl Service {
    pub(super) async fn run_turn(
        self: &Arc<Self>,
        turn: Arc<TurnCtx>,
        provider: Arc<dyn AgentProvider>,
        prompt: Prompt,
        question: Message,
    ) {
        self.publish_agent(AgentEvent::TurnStarted {
            turn_id: turn.turn_id.clone(),
            thread_id: turn.thread_id.clone(),
            message_id: turn.message_id.clone(),
            provider_id: turn.provider_id.clone(),
            question,
        })
        .await;

        let (events_tx, mut events_rx) = mpsc::channel(self.limits.provider_events_max);
        let (settle, mut settle_requests) = mpsc::channel(1);
        let host = Arc::new(TurnTools {
            tools: self.tool_host(turn.actor()),
            settle,
        });
        let stop_rx = turn.asking.watch();
        let mut task =
            tokio::spawn(async move { provider.prompt(prompt, host, events_tx, stop_rx).await });
        let grace = Duration::from_millis(self.limits.metadata.timeout_ms);
        let mut stop_watch = turn.asking.watch();
        let mut abandon_at: Option<tokio::time::Instant> = None;

        let mut talking = true;

        let joined = loop {
            tokio::select! {
                event = events_rx.recv(), if talking => match event {
                    Some(event) => self.take_event(&turn, event).await,
                    None => talking = false,
                },
                joined = &mut task, if !talking => break joined,
                Some(settled) = settle_requests.recv() => {
                    for _ in 0..events_rx.len() {
                        let Ok(event) = events_rx.try_recv() else { break };
                        self.take_event(&turn, event).await;
                    }
                    let _ = settled.send(());
                }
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

        // A call that was given up leaves its query behind, and nobody waits for that any more.
        self.queries.stop_for_thread(&turn.thread_id);
        let (mut outcome, mut error) = outcome_of(joined, turn.asking.stopped());
        while let Ok(event) = events_rx.try_recv() {
            self.take_event(&turn, event).await;
        }
        if outcome == TurnOutcome::Completed {
            error = without_answer(&turn.draft.read().0);
            if error.is_some() {
                outcome = TurnOutcome::Failed;
            }
        }
        self.close_parts(&turn, error.as_ref()).await;
        let id = turn.thread_id.clone();
        let now = stamp(self.clock.now());
        let _ = self.store.call(move |db| db.touch_thread(&id, &now)).await;
        self.turns.end(&turn.thread_id);
        self.publish_agent(AgentEvent::TurnFinished {
            turn_id: turn.turn_id.clone(),
            thread_id: turn.thread_id.clone(),
            message_id: turn.message_id.clone(),
            outcome,
            error,
        })
        .await;
    }

    /// Adds what the agent said to its message.
    async fn take_event(&self, turn: &TurnCtx, event: ProviderEvent) {
        match event {
            ProviderEvent::Text(text) => {
                let change = Self::append_text(turn, &text);
                self.publish_agent(AgentEvent::TextDelta {
                    turn_id: turn.turn_id.clone(),
                    thread_id: turn.thread_id.clone(),
                    message_id: turn.message_id.clone(),
                    change,
                    text,
                })
                .await;
            }
        }
    }

    /// Nothing runs any more, so no tool is shown as running and no question as open. An error is part of the message.
    /// Windows get the error with the end of the turn.
    async fn close_parts(&self, turn: &TurnCtx, error: Option<&ServiceError>) {
        let (parts, _) = turn.draft.read();
        for part in parts {
            match part {
                MessagePart::Tool { mut activity } if activity.state == ToolState::Running => {
                    activity.state = ToolState::Cancelled;
                    // "Running a query" was what it did. The history says that it was stopped.
                    let mut step = activity.summary.chars();
                    if let Some(first) = step.next() {
                        activity.summary =
                            format!("Stopped: {}{}", first.to_lowercase(), step.as_str());
                    }
                    self.upsert_tool(turn, activity).await;
                }
                MessagePart::Access {
                    request,
                    decision: AccessDecision::Pending,
                } => self.expire_request(turn, &request.id).await,
                _ => {}
            }
        }
        if let Some(error) = error {
            turn.draft.change(|parts| {
                parts.push(MessagePart::Notice {
                    text: error.message.clone(),
                });
            });
        }
        self.persist_parts(turn).await;
    }
}
