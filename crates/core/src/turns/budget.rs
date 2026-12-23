//! How much of a conversation fits in what an agent is told. Pure: the service loads the messages
//! and the lines about tabs, and this decides what stays.

use crate::util::shorten;
use mirno_agents::{Said, Speaker};
use std::collections::VecDeque;

pub(super) fn length(text: &str) -> usize {
    text.chars().count()
}

/// What is left of a limit in characters.
pub(super) struct Room(usize);

impl Room {
    pub(super) fn new(most: usize) -> Self {
        Self(most)
    }

    pub(super) fn left(&self) -> usize {
        self.0
    }

    /// Uses `size` of it, or nothing when it does not fit.
    pub(super) fn take(&mut self, size: usize) -> bool {
        match self.0.checked_sub(size) {
            Some(left) => {
                self.0 = left;
                true
            }
            None => false,
        }
    }
}

fn said(by: Speaker, text: impl Into<String>) -> Said {
    Said {
        by,
        text: text.into(),
    }
}

/// What an agent said for one exchange: the question, its answer and the lines about the queries
/// behind it.
pub(super) struct Spoken {
    pub question: String,
    pub answer: String,
    /// Each line is put after the answer, set apart by a blank line.
    pub tabs: Vec<String>,
}

/// One exchange, from the oldest of those that may still fit.
pub(super) struct Candidate<'a> {
    /// The summary the person sent with the question, if any.
    pub summary: Option<&'a str>,
    /// `None` when the agent failed at once and has nothing to add.
    pub spoken: Option<Spoken>,
}

/// Builds the history from the latest exchange back, until there is no room left.
pub(super) struct History {
    room: Room,
    /// The latest summary of all, which is always told: where it stands and what it says.
    latest_summary: Option<(usize, String)>,
    said: VecDeque<Said>,
    /// The oldest exchange that was taken.
    reached: usize,
    is_latest_answer: bool,
}

impl History {
    /// `exchanges` is how many there are. `latest_summary` is the one of the latest exchange that
    /// had one, and `new_summary` goes along with the new question.
    pub(super) fn new(
        most: usize,
        exchanges: usize,
        latest_summary: Option<(usize, &str)>,
        new_summary: Option<&str>,
    ) -> Self {
        // What is reserved may be more than the whole limit. Then nothing else fits.
        let reserved =
            latest_summary.map_or(0, |(_, text)| length(text)) + new_summary.map_or(0, length);
        let room = Room::new(most.saturating_sub(reserved));
        let mut said_so_far = VecDeque::new();
        if let Some(text) = new_summary {
            said_so_far.push_front(said(Speaker::Summary, text));
        }
        Self {
            room,
            latest_summary: latest_summary.map(|(at, text)| (at, text.to_owned())),
            said: said_so_far,
            reached: exchanges,
            is_latest_answer: true,
        }
    }

    /// Takes exchange `at` in front of those taken so far. False when it does not fit, and then no
    /// older one is asked for.
    pub(super) fn take(&mut self, at: usize, candidate: Candidate<'_>) -> bool {
        let counted = self
            .latest_summary
            .as_ref()
            .is_none_or(|(latest, _)| *latest != at);
        let mut size = candidate.summary.filter(|_| counted).map_or(0, length);
        let mut spoken = None;
        if let Some(Spoken {
            question,
            mut answer,
            tabs,
        }) = candidate.spoken
        {
            let tabs: String = tabs.iter().map(|line| format!("\n\n{line}")).collect();
            // A follow-up is about the latest answer, so of that one at least the start is kept,
            // and its queries.
            let left = self
                .room
                .left()
                .saturating_sub(size + length(&question) + length(&tabs));
            if self.is_latest_answer {
                shorten(&mut answer, left);
            }
            self.is_latest_answer = false;
            answer.push_str(&tabs);
            size += length(&question) + length(&answer);
            spoken = Some((question, answer));
        }
        if !self.room.take(size) {
            return false;
        }
        self.reached = at;
        if let Some((question, answer)) = spoken {
            self.said.push_front(said(Speaker::Agent, answer));
            self.said.push_front(said(Speaker::Person, question));
        }
        if let Some(text) = candidate.summary {
            self.said.push_front(said(Speaker::Summary, text));
        }
        true
    }

    /// The history, with the latest summary in front when what was taken does not reach it.
    pub(super) fn finish(mut self) -> Vec<Said> {
        if let Some((at, text)) = self.latest_summary
            && at < self.reached
        {
            self.said.push_front(said(Speaker::Summary, text));
        }
        self.said.into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spoken(question: &str, answer: &str) -> Option<Spoken> {
        Some(Spoken {
            question: question.to_owned(),
            answer: answer.to_owned(),
            tabs: Vec::new(),
        })
    }

    fn plain(question: &str, answer: &str) -> Candidate<'static> {
        Candidate {
            summary: None,
            spoken: spoken(question, answer),
        }
    }

    fn texts(history: &[Said]) -> Vec<&str> {
        history.iter().map(|said| said.text.as_str()).collect()
    }

    /// Takes exchanges from the latest back, as the service does.
    fn build(mut history: History, exchanges: Vec<Candidate<'_>>) -> Vec<Said> {
        for (at, candidate) in exchanges.into_iter().enumerate().rev() {
            if !history.take(at, candidate) {
                break;
            }
        }
        history.finish()
    }

    #[test]
    fn room_is_taken_only_when_it_fits() {
        let mut room = Room::new(10);
        assert!(room.take(6));
        assert!(!room.take(5));
        assert_eq!(room.left(), 4);
        assert!(room.take(4));
        assert_eq!(room.left(), 0);
    }

    #[test]
    fn everything_that_fits_is_told_oldest_first() {
        let history = History::new(100, 2, None, None);
        let said = build(history, vec![plain("q1", "a1"), plain("q2", "a2")]);
        assert_eq!(texts(&said), ["q1", "a1", "q2", "a2"]);
        let by: Vec<&Speaker> = said.iter().map(|s| &s.by).collect();
        assert_eq!(
            by,
            [
                &Speaker::Person,
                &Speaker::Agent,
                &Speaker::Person,
                &Speaker::Agent
            ]
        );
    }

    #[test]
    fn the_oldest_exchanges_go_when_there_is_no_room() {
        let history = History::new(8, 3, None, None);
        let said = build(
            history,
            vec![plain("q1", "a1"), plain("q2", "a2"), plain("q3", "a3")],
        );
        assert_eq!(texts(&said), ["q2", "a2", "q3", "a3"]);
    }

    #[test]
    fn of_the_latest_answer_the_start_is_kept_and_its_queries() {
        let history = History::new(60, 1, None, None);
        let long = "x".repeat(200);
        let candidate = Candidate {
            summary: None,
            spoken: Some(Spoken {
                question: "q".to_owned(),
                answer: long,
                tabs: vec!["[Query]".to_owned()],
            }),
        };
        let said = build(history, vec![candidate]);
        let answer = &said[1].text;
        assert!(answer.ends_with("\n\n[Query]"), "{answer}");
        assert!(answer.contains("[The rest is left out.]"), "{answer}");
        assert!(length(&said[0].text) + length(answer) <= 60);
    }

    #[test]
    fn the_latest_summary_is_told_even_when_what_it_stood_in_front_of_is_not() {
        // Exchange 0 had the summary. It does not fit, and neither does exchange 1.
        let history = History::new(30, 2, Some((0, "the summary")), None);
        let old = Candidate {
            summary: Some("the summary"),
            spoken: spoken(&"q".repeat(40), "a"),
        };
        let said = build(history, vec![old, plain("q2", "a2")]);
        assert_eq!(texts(&said), ["the summary", "q2", "a2"]);
    }

    #[test]
    fn a_summary_is_told_once_when_its_exchange_is_taken() {
        let history = History::new(100, 2, Some((0, "sum")), Some("new"));
        let first = Candidate {
            summary: Some("sum"),
            spoken: spoken("q1", "a1"),
        };
        let said = build(history, vec![first, plain("q2", "a2")]);
        assert_eq!(texts(&said), ["sum", "q1", "a1", "q2", "a2", "new"]);
    }
}
