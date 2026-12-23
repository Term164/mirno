//! A summary for an agent that takes over from another. Mirno writes the draft itself, from what it
//! stored: the other agent is not asked, and may no longer be able to answer. A person checks it
//! before anything is sent.

use super::history::{Exchange, exchanges, shorten};
use crate::{
    Service,
    util::{not_found, quote},
};
use mirno_contracts::{Message, MessagePart, ServiceError, SummaryDraft, ThreadId};
use std::collections::VecDeque;

const LEFT_OUT: &str = "Earlier questions are left out.";
const BETWEEN: &str = "\n\n";

/// What others answered since this provider last did, or was last sent a summary.
fn missed<'a>(messages: &'a [Message], provider: &str) -> Vec<Exchange<'a>> {
    let mut missed: Vec<Exchange> = exchanges(messages)
        .rev()
        .take_while(|e| !(e.is_by(provider) && (e.has_answer() || e.summary().is_some())))
        .filter(|e| !e.is_by(provider) && e.has_answer())
        .collect();
    missed.reverse();
    missed
}

/// The latest entries that fit, oldest first.
fn fit(entries: &[String], most: usize) -> String {
    let length = |text: &str| text.chars().count();
    let whole = entries.join(BETWEEN);
    if length(&whole) <= most {
        return whole;
    }
    let mut room = most.saturating_sub(length(LEFT_OUT));
    let mut kept = VecDeque::new();
    for entry in entries.iter().rev() {
        let size = length(BETWEEN) + length(entry);
        if size > room {
            break;
        }
        room -= size;
        kept.push_front(entry.as_str());
    }
    if let (true, Some(latest)) = (kept.is_empty(), entries.last()) {
        let mut latest = latest.clone();
        shorten(&mut latest, most);
        return latest;
    }
    kept.push_front(LEFT_OUT);
    Vec::from(kept).join(BETWEEN)
}

impl Service {
    pub(crate) async fn draft_summary(
        &self,
        thread: &ThreadId,
        provider_id: &str,
    ) -> Result<Option<SummaryDraft>, ServiceError> {
        let (_, provider) = self
            .providers
            .get(provider_id)
            .ok_or_else(|| not_found("provider"))?;
        let id = thread.clone();
        let messages = self
            .db(move |db| {
                let found = db.get_thread(&id)?;
                found.map(|_| db.list_messages(&id)).transpose()
            })
            .await?
            .ok_or_else(|| not_found("thread"))?;
        let missed = missed(&messages, &provider.name);
        if missed.is_empty() {
            return Ok(None);
        }
        let mut answered_by = Vec::new();
        let mut entries = Vec::with_capacity(missed.len());
        for exchange in missed {
            let author = exchange.answered.author.clone().unwrap_or_default();
            entries.push(self.entry(exchange, &author).await);
            if !answered_by.contains(&author) {
                answered_by.push(author);
            }
        }
        Ok(Some(SummaryDraft {
            answered_by,
            text: fit(&entries, self.limits.agent_summary_max_chars),
        }))
    }

    /// The question and the queries behind the answer. The answer itself can hold values from a
    /// database, so it is left out. A tab that is gone is left out too.
    async fn entry(&self, exchange: Exchange<'_>, author: &str) -> String {
        let mut text = format!("Question to {author}: {}", exchange.question());
        for part in &exchange.answered.parts {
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
            let Some(ran) = artifact.versions.iter().find(|v| v.version == *version) else {
                continue;
            };
            let place = self
                .runtime(&artifact.target.connection_id)
                .map(|rt| format!(" on {}", rt.view().name))
                .unwrap_or_default();
            text.push_str(&format!(
                "\nQuery {}{place}:\n{}",
                quote(title),
                ran.sql.trim()
            ));
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::fit;

    fn entries(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|&text| text.to_owned()).collect()
    }

    #[test]
    fn the_oldest_entries_go_first_and_the_text_says_so() {
        let long = "é".repeat(40);
        assert_eq!(fit(&entries(&["one", "two"]), 80), "one\n\ntwo");
        let cut = fit(&entries(&[&long, "two", "three"]), 45);
        assert_eq!(cut, "Earlier questions are left out.\n\ntwo\n\nthree");
        assert_eq!(cut.chars().count(), 43);
    }

    #[test]
    fn of_one_that_is_too_long_the_start_is_kept() {
        let cut = fit(&entries(&["one", &"é".repeat(90)]), 60);
        assert!(cut.starts_with('é') && cut.ends_with(']'), "{cut}");
        assert_eq!(cut.chars().count(), 60);
    }
}
