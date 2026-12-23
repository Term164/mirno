//! Who decides when a window closes.
//!
//! The host does. When the person asks to close a window (the title bar, the keyboard, Quit) the
//! host holds the close and asks the page through a channel the page opened. The page answers
//! "close" or "stay" with a command of its own window. A page that has not answered within
//! `windows.closeAnswerMs` loses the vote and the window closes, so a page that hangs can always
//! be closed. A page that never opened a channel cannot be asked and is closed at once.
//!
//! This file is the bookkeeping, with no window in it, so the rules can be tested. `lib.rs` holds
//! the glue to the windows.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};

/// What the page receives when it is asked. It carries nothing: the answer is about the window
/// that asked.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct CloseAsk {}

/// Sends the question to a page. Returns false when the page cannot be reached any more.
pub type Ask = Arc<dyn Fn() -> bool + Send + Sync>;

/// What the host does next after a close was requested.
#[derive(Debug, PartialEq, Eq)]
pub enum Step {
    /// Nobody can be asked: close the window.
    CloseNow,
    /// The page was asked. Close the window if this question is still open after the limit.
    Wait(u64),
    /// The page is already thinking about an earlier request. Do nothing more.
    Asking,
}

/// What a page answers: end its window, or keep it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Decision {
    Close,
    Stay,
}

struct Entry {
    ask: Ask,
    open: Option<u64>,
}

#[derive(Default)]
pub struct CloseDesk {
    pages: Mutex<HashMap<String, Entry>>,
    next: AtomicU64,
    /// A window to close once another one has gone, as `(waited for, then closed)`. Closing the
    /// main window first asks the setup window that depends on it.
    then: Mutex<Option<(String, String)>>,
}

fn locked<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl CloseDesk {
    /// A page opens its channel. A page that reloads opens a new one, which replaces the old.
    pub fn watch(&self, label: &str, ask: Ask) {
        locked(&self.pages).insert(label.to_owned(), Entry { ask, open: None });
    }

    /// Asks the page, unless it is already being asked.
    pub fn requested(&self, label: &str) -> Step {
        let mut pages = locked(&self.pages);
        let Some(entry) = pages.get_mut(label) else {
            return Step::CloseNow;
        };
        if entry.open.is_some() {
            return Step::Asking;
        }
        if !(entry.ask)() {
            return Step::CloseNow;
        }
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        entry.open = Some(id);
        Step::Wait(id)
    }

    /// The page answered. "Stay" also drops a window that was waiting for this one to go.
    pub fn answered(&self, label: &str, decision: Decision) {
        if let Some(entry) = locked(&self.pages).get_mut(label) {
            entry.open = None;
        }
        if decision == Decision::Stay {
            let mut then = locked(&self.then);
            if then.as_ref().is_some_and(|(waited, _)| waited == label) {
                *then = None;
            }
        }
    }

    /// The time ran out. True when this very question was still unanswered.
    pub fn expired(&self, label: &str, id: u64) -> bool {
        let mut pages = locked(&self.pages);
        match pages.get_mut(label) {
            Some(entry) if entry.open == Some(id) => {
                entry.open = None;
                true
            }
            _ => false,
        }
    }

    pub fn close_after(&self, waited: &str, then: &str) {
        *locked(&self.then) = Some((waited.to_owned(), then.to_owned()));
    }

    /// The window is gone. Returns the window that was waiting for it, if any.
    pub fn gone(&self, label: &str) -> Option<String> {
        locked(&self.pages).remove(label);
        let mut then = locked(&self.then);
        match then.take() {
            Some((waited, next)) if waited == label => Some(next),
            other => {
                *then = other;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    fn page(reachable: bool) -> (Ask, Arc<AtomicUsize>) {
        let asked = Arc::new(AtomicUsize::new(0));
        let counter = asked.clone();
        let ask: Ask = Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
            reachable
        });
        (ask, asked)
    }

    #[test]
    fn a_page_that_never_opened_a_channel_is_closed_at_once() {
        assert_eq!(CloseDesk::default().requested("main"), Step::CloseNow);
    }

    #[test]
    fn a_page_that_cannot_be_reached_is_closed_at_once() {
        let desk = CloseDesk::default();
        desk.watch("main", page(false).0);
        assert_eq!(desk.requested("main"), Step::CloseNow);
    }

    #[test]
    fn the_page_is_asked_once_until_it_answers() {
        let desk = CloseDesk::default();
        let (ask, asked) = page(true);
        desk.watch("main", ask);
        let Step::Wait(first) = desk.requested("main") else {
            panic!("the page should be asked")
        };
        assert_eq!(desk.requested("main"), Step::Asking);
        assert_eq!(asked.load(Ordering::SeqCst), 1);
        desk.answered("main", Decision::Stay);
        let Step::Wait(second) = desk.requested("main") else {
            panic!("a new request asks again")
        };
        assert_ne!(first, second);
        assert_eq!(asked.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_page_that_does_not_answer_loses_the_vote_and_an_answer_cancels_the_clock() {
        let desk = CloseDesk::default();
        desk.watch("setup", page(true).0);
        let Step::Wait(hung) = desk.requested("setup") else {
            panic!()
        };
        assert!(desk.expired("setup", hung));
        assert!(!desk.expired("setup", hung), "only once");
        let Step::Wait(answered) = desk.requested("setup") else {
            panic!()
        };
        desk.answered("setup", Decision::Stay);
        assert!(!desk.expired("setup", answered));
    }

    #[test]
    fn a_reloaded_page_replaces_the_old_channel() {
        let desk = CloseDesk::default();
        let (old, old_asked) = page(true);
        let (new, new_asked) = page(true);
        desk.watch("main", old);
        desk.watch("main", new);
        assert!(matches!(desk.requested("main"), Step::Wait(_)));
        assert_eq!(old_asked.load(Ordering::SeqCst), 0);
        assert_eq!(new_asked.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn closing_main_waits_for_setup_and_stays_open_when_setup_says_stay() {
        let desk = CloseDesk::default();
        desk.watch("setup", page(true).0);
        desk.close_after("setup", "main");
        assert!(matches!(desk.requested("setup"), Step::Wait(_)));
        desk.answered("setup", Decision::Stay);
        assert_eq!(desk.gone("setup"), None);

        desk.watch("setup", page(true).0);
        desk.close_after("setup", "main");
        assert!(matches!(desk.requested("setup"), Step::Wait(_)));
        desk.answered("setup", Decision::Close);
        assert_eq!(desk.gone("setup"), Some("main".to_owned()));
        assert_eq!(desk.gone("setup"), None, "the follow-up is used once");
    }

    #[test]
    fn another_window_going_does_not_release_the_follow_up() {
        let desk = CloseDesk::default();
        desk.close_after("setup", "main");
        assert_eq!(desk.gone("other"), None);
        assert_eq!(desk.gone("setup"), Some("main".to_owned()));
    }
}
