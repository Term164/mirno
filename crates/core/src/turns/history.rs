//! What an agent is reminded of. The conversation is kept by Mirno, encrypted, and not by the
//! agent's own program, so each answer starts with what was said before.

use crate::{
    Service,
    util::{quote, shorten},
};
use mirno_agents::{Said, Speaker};
use mirno_contracts::{Artifact, Message, MessagePart, MessageRole, ServiceError, ThreadId};
use std::collections::VecDeque;

/// The words of a message. Tool lines, notices and access cards are for people.
fn words(message: &Message) -> String {
    let parts: Vec<&str> = message
        .parts
        .iter()
        .filter_map(|part| match part {
            MessagePart::Text { text } if !text.trim().is_empty() => Some(text.trim()),
            _ => None,
        })
        .collect();
    parts.join("\n\n")
}

fn summary(message: &Message) -> Option<&str> {
    message.parts.iter().find_map(|part| match part {
        MessagePart::Summary { text } => Some(text.as_str()),
        _ => None,
    })
}

/// A question and what became of it.
#[derive(Clone, Copy)]
pub(super) struct Exchange<'a> {
    pub asked: &'a Message,
    pub answered: &'a Message,
}

impl Exchange<'_> {
    pub fn is_by(&self, provider_id: &str) -> bool {
        self.answered.provider_id.as_deref() == Some(provider_id)
    }

    /// Whether the agent got as far as saying or running something.
    pub fn has_answer(&self) -> bool {
        !words(self.answered).is_empty()
            || self
                .answered
                .parts
                .iter()
                .any(|part| matches!(part, MessagePart::Artifact { .. }))
    }

    pub fn question(&self) -> String {
        words(self.asked)
    }

    pub fn summary(&self) -> Option<&str> {
        summary(self.asked)
    }
}

/// Every question with its answer, which is always the next message, oldest first. A question
/// without one has nothing to add.
pub(super) fn exchanges(messages: &[Message]) -> impl DoubleEndedIterator<Item = Exchange<'_>> {
    messages
        .iter()
        .zip(messages.iter().skip(1))
        .filter(|(asked, answered)| {
            asked.role == MessageRole::User && answered.role == MessageRole::Agent
        })
        .map(|(asked, answered)| Exchange { asked, answered })
}

/// A query behind an answer.
pub(super) struct Ran {
    pub title: String,
    pub artifact: Artifact,
    /// Which of its versions.
    pub at: usize,
}

pub(super) fn length(text: &str) -> usize {
    text.chars().count()
}

fn said(by: Speaker, text: impl Into<String>) -> Said {
    Said {
        by,
        text: text.into(),
    }
}

impl Service {
    /// The latest exchanges that fit, oldest first, and then the summary that goes along with the
    /// new question. What was asked of another provider stays between the person and that one,
    /// unless they sent a summary of it. The latest summary is always kept.
    pub(super) async fn history(
        &self,
        thread: &ThreadId,
        provider_id: &str,
        new_summary: Option<&str>,
    ) -> Result<Vec<Said>, ServiceError> {
        let id = thread.clone();
        let messages = self.db(move |db| db.list_messages(&id)).await?;
        let own: Vec<Exchange> = exchanges(&messages)
            .filter(|e| e.is_by(provider_id))
            .collect();
        let latest = own.iter().rposition(|e| e.summary().is_some());
        let kept = latest.and_then(|at| own[at].summary());
        let mut room = self
            .limits
            .agent_history_max_chars
            .saturating_sub(length(kept.unwrap_or_default()))
            .saturating_sub(length(new_summary.unwrap_or_default()));
        let mut history = VecDeque::new();
        if let Some(text) = new_summary {
            history.push_front(said(Speaker::Summary, text));
        }
        let mut is_latest_answer = true;
        let mut reached = own.len();
        for (at, exchange) in own.iter().enumerate().rev() {
            let summary = exchange.summary().filter(|_| Some(at) != latest);
            let mut size = length(summary.unwrap_or_default());
            // An answer that failed at once has nothing to add, but its summary is still needed.
            let mut spoken = None;
            if exchange.has_answer() {
                let question = exchange.question();
                let mut answer = words(exchange.answered);
                let mut tabs = String::new();
                for line in self.tabs_of(exchange.answered).await {
                    tabs.push_str("\n\n");
                    tabs.push_str(&line);
                }
                // A follow-up is about the latest answer, so of that one at least the start is
                // kept, and its queries.
                let left = room.saturating_sub(size + length(&question) + length(&tabs));
                if is_latest_answer {
                    shorten(&mut answer, left);
                }
                is_latest_answer = false;
                answer.push_str(&tabs);
                size += length(&question) + length(&answer);
                spoken = Some((question, answer));
            }
            if size > room {
                break;
            }
            room -= size;
            reached = at;
            if let Some((question, answer)) = spoken {
                history.push_front(said(Speaker::Agent, answer));
                history.push_front(said(Speaker::Person, question));
            }
            if let Some(text) = exchange.summary() {
                history.push_front(said(Speaker::Summary, text));
            }
        }
        if let (Some(at), Some(text)) = (latest, kept)
            && at < reached
        {
            history.push_front(said(Speaker::Summary, text));
        }
        Ok(history.into())
    }

    /// The queries of an answer, so a follow-up can build on them.
    async fn tabs_of(&self, message: &Message) -> Vec<String> {
        let mut lines = Vec::new();
        for Ran {
            title,
            artifact,
            at,
        } in self.ran_for(message).await
        {
            let ran = &artifact.versions[at];
            let result = ran
                .result
                .as_ref()
                .map_or("none".to_owned(), |r| r.result_id.to_string());
            lines.push(format!(
                "[Query {}, tab id {}, connection id {}, result id {result}: {}]",
                quote(&title),
                artifact.id,
                artifact.target.connection_id,
                quote(&ran.sql)
            ));
        }
        lines
    }

    /// What ran for an answer. A tab that is gone is left out.
    pub(super) async fn ran_for(&self, message: &Message) -> Vec<Ran> {
        let mut found = Vec::new();
        for part in &message.parts {
            let MessagePart::Artifact {
                artifact_id,
                version: Some(version),
                title,
            } = part
            else {
                continue;
            };
            let Ok(artifact) = self.load_artifact(artifact_id).await else {
                continue;
            };
            if let Some(at) = artifact.versions.iter().position(|v| v.version == *version) {
                found.push(Ran {
                    title: title.clone(),
                    artifact,
                    at,
                });
            }
        }
        found
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    fn message(role: MessageRole, provider_id: Option<&str>, text: &str) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": text, "threadId": "thr_test", "role": role,
            "providerId": provider_id, "author": "The same name",
            "target": { "projectId": "prj", "connectionId": "con", "revision": 1, "database": "db" },
            "createdAt": "2026-12-22T10:00:00Z", "parts": [{ "kind": "text", "text": text }],
        }))
        .unwrap()
    }

    #[test]
    fn an_exchange_is_a_question_with_its_answer() {
        let asked = |text| message(MessageRole::User, None, text);
        let answered = |by, text| message(MessageRole::Agent, Some(by), text);
        let messages = [
            asked("q1"),
            answered("one", "a1"),
            asked("q2"),
            answered("two", "a2"),
            asked("never answered"),
            asked("q3"),
            answered("one", "a3"),
        ];
        let found: Vec<(String, String)> = exchanges(&messages)
            .filter(|e| e.is_by("one"))
            .map(|e| (e.question(), words(e.answered)))
            .collect();
        let pair = |q: &str, a: &str| (q.to_owned(), a.to_owned());
        assert_eq!(found, [pair("q1", "a1"), pair("q3", "a3")]);
    }
}
