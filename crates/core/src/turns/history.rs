//! What an agent is reminded of. The conversation is kept by Mirno, encrypted, and not by the
//! agent's own program, so each answer starts with what was said before.

use crate::{Service, util::quote};
use mirno_agents::{Said, Speaker};
use mirno_contracts::{Message, MessagePart, MessageRole, ServiceError, ThreadId};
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

/// Questions this provider answered, each with its answer. What was asked of another provider
/// stays between the person and that one. A question without an answer has nothing to add.
/// Messages hold the name of a provider, so no two providers may share one.
fn exchanges<'a>(messages: &'a [Message], provider: &str) -> Vec<(&'a Message, &'a Message)> {
    messages
        .iter()
        .zip(messages.iter().skip(1))
        .filter(|(asked, answered)| {
            asked.role == MessageRole::User
                && answered.role == MessageRole::Agent
                && answered.author.as_deref() == Some(provider)
        })
        .collect()
}

/// Cuts at a character, and says so within the same length.
fn shorten(text: &mut String, most: usize) {
    const CUT: &str = " [The rest is left out.]";
    if text.chars().count() <= most {
        return;
    }
    let kept = most.saturating_sub(CUT.chars().count());
    *text = text
        .chars()
        .take(kept)
        .chain(CUT.chars())
        .take(most)
        .collect();
}

impl Service {
    /// The latest exchanges that fit, oldest first.
    pub(super) async fn history(
        &self,
        thread: &ThreadId,
        provider: &str,
    ) -> Result<Vec<Said>, ServiceError> {
        let id = thread.clone();
        let messages = self.db(move |db| db.list_messages(&id)).await?;
        let mut room = self.limits.agent_history_max_chars;
        let mut history = VecDeque::new();
        for (asked, answered) in exchanges(&messages, provider).into_iter().rev() {
            let question = words(asked);
            let mut answer = words(answered);
            let mut tabs = String::new();
            for line in self.tabs_of(answered).await {
                tabs.push_str("\n\n");
                tabs.push_str(&line);
            }
            if answer.is_empty() && tabs.is_empty() {
                continue;
            }
            // A follow-up is about the latest answer, so of that one at least the start is kept,
            // and its queries.
            let left = room.saturating_sub(question.chars().count() + tabs.chars().count());
            if history.is_empty() && left > 0 {
                shorten(&mut answer, left);
            }
            answer.push_str(&tabs);
            let size = question.chars().count() + answer.chars().count();
            if size > room {
                break;
            }
            room -= size;
            for (by, text) in [(Speaker::Agent, answer), (Speaker::Person, question)] {
                history.push_front(Said { by, text });
            }
        }
        Ok(history.into())
    }

    /// The queries of an answer, so a follow-up can build on them. A tab that is gone is left out.
    async fn tabs_of(&self, message: &Message) -> Vec<String> {
        let mut lines = Vec::new();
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
            if let Some(ran) = artifact.versions.iter().find(|v| v.version == *version) {
                let result = ran
                    .result
                    .as_ref()
                    .map_or("none".to_owned(), |r| r.result_id.to_string());
                lines.push(format!(
                    "[Query {}, tab id {artifact_id}, connection id {}, result id {result}: {}]",
                    quote(title),
                    artifact.target.connection_id,
                    quote(&ran.sql)
                ));
            }
        }
        lines
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    fn message(role: MessageRole, author: Option<&str>, text: &str) -> Message {
        serde_json::from_value(serde_json::json!({
            "id": text, "threadId": "thr_test", "role": role, "author": author,
            "target": { "projectId": "prj", "connectionId": "con", "revision": 1, "database": "db" },
            "createdAt": "2026-12-22T10:00:00Z", "parts": [{ "kind": "text", "text": text }],
        }))
        .unwrap()
    }

    #[test]
    fn only_what_this_provider_answered_is_sent_back_to_it() {
        let asked = |text| message(MessageRole::User, None, text);
        let answered = |by, text| message(MessageRole::Agent, Some(by), text);
        let messages = [
            asked("q1"),
            answered("One", "a1"),
            asked("q2"),
            answered("Two", "a2"),
            asked("never answered"),
            asked("q3"),
            answered("One", "a3"),
        ];
        let found: Vec<(String, String)> = exchanges(&messages, "One")
            .into_iter()
            .map(|(q, a)| (words(q), words(a)))
            .collect();
        let pair = |q: &str, a: &str| (q.to_owned(), a.to_owned());
        assert_eq!(found, [pair("q1", "a1"), pair("q3", "a3")]);
    }
}
