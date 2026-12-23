//! The parts of an agent's message, kept as they arrive.

use crate::{Service, state::TurnCtx};
use mirno_contracts::{AccessDecision, AccessRequestId, AgentEvent, MessagePart, ToolActivity};

impl Service {
    pub(super) async fn persist_parts(&self, turn: &TurnCtx) {
        // One at a time, so that an older message is never written over a newer one.
        let _storing = turn.storing.lock().await;
        let (parts, _) = turn.draft.read();
        let id = turn.message_id.clone();
        if let Err(error) = self
            .store
            .call(move |db| db.set_message_parts(&id, &parts))
            .await
        {
            tracing::warn!(error = %error, "message parts could not be stored");
        }
    }

    pub(crate) async fn push_part(&self, turn: &TurnCtx, part: MessagePart) {
        let change = turn.draft.change(|parts| parts.push(part.clone()));
        self.persist_parts(turn).await;
        self.publish_agent(AgentEvent::Part {
            turn_id: turn.turn_id.clone(),
            thread_id: turn.thread_id.clone(),
            message_id: turn.message_id.clone(),
            change,
            part,
        })
        .await;
    }

    /// Adds or replaces the tool part with the same call id.
    pub(crate) async fn upsert_tool(&self, turn: &TurnCtx, activity: ToolActivity) {
        let change = turn.draft.change(|parts| {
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
        });
        self.persist_parts(turn).await;
        self.publish_agent(AgentEvent::Tool {
            turn_id: turn.turn_id.clone(),
            thread_id: turn.thread_id.clone(),
            message_id: turn.message_id.clone(),
            change,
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
        turn.draft.change(|parts| {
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
        });
        self.persist_parts(turn).await;
    }

    pub(super) fn append_text(turn: &TurnCtx, text: &str) -> u32 {
        turn.draft.change(|parts| match parts.last_mut() {
            Some(MessagePart::Text { text: existing }) => existing.push_str(text),
            _ => parts.push(MessagePart::Text {
                text: text.to_owned(),
            }),
        })
    }
}
