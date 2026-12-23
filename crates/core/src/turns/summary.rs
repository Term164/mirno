//! A summary for an agent that takes over from another. Mirno writes the draft itself, from what it
//! stored: the other agent is not asked, and may no longer be able to answer. A person checks it
//! before anything is sent.

use super::history::{Exchange, Ran, exchanges, length};
use crate::{
    Service,
    util::{not_found, quote, shorten},
};
use mirno_contracts::{Message, ServiceError, SummaryDraft, ThreadId};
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

/// The latest entries that fit, oldest first. `is_all` is false when there are older ones still.
fn fit(entries: &[String], is_all: bool, most: usize) -> String {
    let whole = entries.join(BETWEEN);
    if is_all && length(&whole) <= most {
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
        kept.push_front(entry.clone());
    }
    if let (true, Some(latest)) = (kept.is_empty(), entries.last()) {
        let mut latest = latest.clone();
        if is_all && entries.len() == 1 {
            shorten(&mut latest, most);
            return latest;
        }
        shorten(&mut latest, room.saturating_sub(length(BETWEEN)));
        kept.push_front(latest);
    }
    kept.push_front(LEFT_OUT.to_owned());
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
        let most = self.limits.agent_summary_max_chars;
        let mut answered_by = Vec::new();
        for exchange in &missed {
            let author = author(exchange);
            if !answered_by.contains(&author) {
                answered_by.push(author);
            }
        }
        // From the latest back, and no further than there is room for.
        let mut entries = Vec::new();
        let mut size = 0;
        for exchange in missed.iter().rev() {
            if size > most {
                break;
            }
            let entry = self.entry(exchange).await;
            size += length(&entry);
            entries.push(entry);
        }
        entries.reverse();
        Ok(Some(SummaryDraft {
            answered_by,
            text: fit(&entries, entries.len() == missed.len(), most),
        }))
    }

    /// The question and the queries behind the answer. The answer itself can hold values from a
    /// database, so it is left out.
    async fn entry(&self, exchange: &Exchange<'_>) -> String {
        let mut text = format!("Question to {}: {}", author(exchange), exchange.question());
        for Ran {
            title,
            artifact,
            at,
        } in self.ran_for(exchange.answered).await
        {
            let place = self
                .runtime(&artifact.target.connection_id)
                .map(|rt| format!(" on {}", rt.view().name))
                .unwrap_or_default();
            let sql = artifact.versions[at].sql.trim();
            text.push_str(&format!("\nQuery {}{place}:\n{sql}", quote(&title)));
        }
        text
    }
}

fn author(exchange: &Exchange) -> String {
    exchange.answered.author.clone().unwrap_or_default()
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
        assert_eq!(fit(&entries(&["one", "two"]), true, 80), "one\n\ntwo");
        let told = "Earlier questions are left out.\n\ntwo\n\nthree";
        assert_eq!(fit(&entries(&[&long, "two", "three"]), true, 45), told);
        assert_eq!(fit(&entries(&["two", "three"]), false, 80), told);
    }

    #[test]
    fn of_one_that_is_too_long_the_start_is_kept() {
        let long = "é".repeat(90);
        let cut = fit(&entries(&[&long]), true, 60);
        assert!(cut.starts_with('é') && cut.ends_with(']'), "{cut}");
        assert_eq!(cut.chars().count(), 60);

        let cut = fit(&entries(&["one", &long]), true, 80);
        assert!(
            cut.starts_with("Earlier questions are left out.\n\né"),
            "{cut}"
        );
        assert!(cut.ends_with(']'));
        assert_eq!(cut.chars().count(), 80);
    }
}
