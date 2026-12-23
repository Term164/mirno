//! Agent turns: one at a time per thread, with parts persisted as they arrive.

mod history;
mod parts;
mod prepare;
mod run;

use crate::{
    Service,
    service::WorkGuard,
    state::{Draft, TurnCtx},
    util::{invalid, not_found},
};
use mirno_agents::Prompt;
use mirno_contracts::{
    ArtifactId, ConnectionId, ErrorCode, Message, MessageId, NextAction, ProviderStatus,
    ServiceError, ThreadId, TurnId,
};
use std::sync::Arc;
use tokio::sync::watch;

/// The title until the first prompt gives a better one.
pub(crate) const NEW_THREAD_TITLE: &str = "New thread";

impl Service {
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
            .db(move |db| db.get_thread(&id))
            .await?
            .ok_or_else(|| not_found("thread"))?;
        let rt = self.runtime(connection_id)?;
        if rt.seed.project_id != thread.project_id {
            return Err(invalid("That connection belongs to a different project."));
        }
        let (provider, info) = self
            .providers
            .get(provider_id)
            .ok_or_else(|| not_found("provider"))?;
        if !matches!(info.status, ProviderStatus::Ready { .. }) {
            return Err(ServiceError::new(
                ErrorCode::ProviderUnavailable,
                format!("{} is not ready to use.", info.name),
            )
            .with_action(NextAction::OpenProviderSetup));
        }

        let turn_id = TurnId::generate();
        let message_id = MessageId::generate();
        let (stop, _) = watch::channel(false);
        let turn = Arc::new(TurnCtx {
            turn_id: turn_id.clone(),
            thread_id: thread_id.clone(),
            message_id: message_id.clone(),
            provider_id: provider_id.to_owned(),
            stop,
            draft: Draft::default(),
            storing: tokio::sync::Mutex::default(),
            refusal: tokio::sync::Mutex::default(),
        });
        self.turns.begin(Arc::clone(&turn))?;
        let setup = async {
            let history = self.history(thread_id, &info.name).await?;
            let (message, context) = self
                .prepare_turn(&thread, &rt, &info.name, text, attachments, &turn)
                .await?;
            Ok((message, context, history))
        };
        let (user_message, context, history) = match setup.await {
            Ok(done) => done,
            Err(error) => {
                self.turns.end(thread_id);
                return Err(error);
            }
        };

        let prompt = Prompt {
            thread_id: thread_id.clone(),
            text: text.to_owned(),
            model,
            connection: rt.view(),
            history,
            context,
            now: self.agent_clock.now(),
        };
        let guard = WorkGuard::new(self);
        let service = Arc::clone(self);
        let question = user_message.clone();
        tokio::spawn(async move {
            let _guard = guard;
            service.run_turn(turn, provider, prompt, question).await;
        });
        Ok(user_message)
    }

    pub(crate) fn stop_turn(&self, thread: &ThreadId) {
        if let Some(turn) = self.turns.get(thread) {
            let _ = turn.stop.send(true);
            self.queries.stop_for_thread(thread);
        }
    }
}
