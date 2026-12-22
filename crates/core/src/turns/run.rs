//! One agent turn, from its start to the moment nothing of it can still arrive.

use crate::{
    Service,
    state::TurnCtx,
    util::{internal, stamp},
};
use mirno_agents::{AgentProvider, Prompt, ProviderEvent};
use mirno_contracts::{AgentEvent, MessagePart, ServiceError, ToolState, TurnOutcome};
use std::{sync::Arc, time::Duration};
use tokio::{sync::mpsc, task::JoinError};

const PROVIDER_EVENT_BUFFER: usize = 64;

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

impl Service {
    pub(super) async fn run_turn(
        self: &Arc<Self>,
        turn: Arc<TurnCtx>,
        provider: Arc<dyn AgentProvider>,
        prompt: Prompt,
    ) {
        self.publish_agent(AgentEvent::TurnStarted {
            turn_id: turn.turn_id.clone(),
            thread_id: turn.thread_id.clone(),
            message_id: turn.message_id.clone(),
            provider_id: turn.provider_id.clone(),
        })
        .await;

        let (events_tx, mut events_rx) = mpsc::channel(PROVIDER_EVENT_BUFFER);
        let host = self.tool_host(turn.actor());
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
                        let change = Self::append_text(&turn, &text);
                        self.publish_agent(AgentEvent::TextDelta {
                            turn_id: turn.turn_id.clone(),
                            thread_id: turn.thread_id.clone(),
                            message_id: turn.message_id.clone(),
                            change,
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

        let (outcome, error) = outcome_of(joined, turn.stopped());
        Self::close_parts(&turn, error.as_ref());
        self.persist_parts(&turn).await;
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

    /// Nothing runs any more, so no tool is shown as running, and an error is part of the message.
    fn close_parts(turn: &TurnCtx, error: Option<&ServiceError>) {
        turn.draft.change(|parts| {
            for part in parts.iter_mut() {
                if let MessagePart::Tool { activity } = part
                    && activity.state == ToolState::Running
                {
                    activity.state = ToolState::Cancelled;
                }
            }
            if let Some(error) = error {
                parts.push(MessagePart::Notice {
                    text: error.message.clone(),
                });
            }
        });
    }
}
