//! Agent turns: one at a time per thread, with parts persisted as they arrive.

mod about;
mod bindings;
mod budget;
mod history;
mod parts;
mod prepare;
mod run;
mod summary;

use crate::{
    Service,
    state::TurnCtx,
    util::{invalid, not_found},
};
use mirno_agents::Prompt;
use mirno_contracts::{
    ArtifactId, ConnectionId, ErrorCode, Message, MessageId, MessagePart, NextAction,
    ProviderStatus, ServiceError, Subject, ThreadId, TurnId,
};
use std::sync::Arc;

/// The title until the first prompt gives a better one.
pub(crate) const NEW_THREAD_TITLE: &str = "New thread";

/// What a person sends to an agent.
pub(crate) struct Asked {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub text: String,
    /// What they let the agent know of a part that another one answered.
    pub summary: Option<String>,
    pub attachments: Vec<ArtifactId>,
    /// The thing on screen they ask about.
    pub about: Option<Subject>,
}

impl Asked {
    /// Without the space around it, and only when there is a question.
    fn tidy(self, summary_max_chars: usize) -> Result<Self, ServiceError> {
        let text = self.text.trim().to_owned();
        if text.is_empty() {
            return Err(invalid("Write a question first."));
        }
        let summary = self
            .summary
            .map(|summary| summary.trim().to_owned())
            .filter(|summary| !summary.is_empty());
        if summary
            .as_ref()
            .is_some_and(|summary| summary.chars().count() > summary_max_chars)
        {
            return Err(invalid(format!(
                "The summary is too long. Shorten it to {summary_max_chars} characters."
            )));
        }
        Ok(Self {
            text,
            summary,
            ..self
        })
    }

    fn parts(&self) -> Vec<MessagePart> {
        let summary = self.summary.clone();
        summary
            .map(|text| MessagePart::Summary { text })
            .into_iter()
            .chain([MessagePart::Text {
                text: self.text.clone(),
            }])
            .collect()
    }
}

impl Service {
    pub(crate) async fn send_prompt(
        self: &Arc<Self>,
        thread_id: &ThreadId,
        connection_id: &ConnectionId,
        provider_id: &str,
        asked: Asked,
    ) -> Result<Message, ServiceError> {
        let guard = self.begin_work()?;
        let asked = asked.tidy(self.limits.agent_summary_max_chars)?;
        let id = thread_id.clone();
        let thread = self
            .db(move |db| db.get_thread(&id))
            .await?
            .ok_or_else(|| not_found("thread"))?;
        let rt = self.runtime(connection_id)?;
        if rt.seed.project_id != thread.project_id {
            return Err(invalid("That connection belongs to a different project."));
        }
        rt.ensure_open_to_agents()?;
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
        let turn = Arc::new(TurnCtx::new(
            turn_id.clone(),
            thread_id.clone(),
            message_id.clone(),
            provider_id.to_owned(),
        ));
        self.turns.begin(Arc::clone(&turn))?;
        let setup = async {
            // The turn can be stopped from here on. Closing may have begun before that.
            self.ensure_open()?;
            let about = match asked.about.clone() {
                Some(subject) => Some(self.about(subject, &rt).await?),
                None => None,
            };
            let history = self
                .history(thread_id, provider_id, asked.summary.as_deref())
                .await?;
            let (message, attached) = self
                .prepare_turn(&thread, &rt, &info.name, &asked, &turn)
                .await?;
            Ok((message, attached, about, history))
        };
        let (user_message, attached, about, history) = match setup.await {
            Ok(done) => done,
            Err(error) => {
                self.turns.end(thread_id);
                return Err(error);
            }
        };

        let prompt = Prompt {
            thread_id: thread_id.clone(),
            text: asked.text,
            model: asked.model,
            effort: asked.effort,
            connection: rt.view(),
            history,
            attached,
            about,
            now: self.agent_clock.now(),
        };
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
            turn.asking.stop();
            self.queries.stop_for_thread(thread);
        }
    }
}
