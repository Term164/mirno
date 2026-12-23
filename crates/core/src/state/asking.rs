use super::refusals::{Asked, Refused};
use mirno_contracts::ServiceError;
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};
use tokio::sync::{OwnedMutexGuard, watch};

/// What somebody needs who can ask a person for access: an agent's turn, or one connection of a
/// paired program.
#[derive(Default)]
pub(crate) struct Asking {
    stop: watch::Sender<bool>,
    /// How many questions have been answered. A call notes it before it waits its turn.
    answered: Arc<AtomicU64>,
    /// Held while a person is asked, so there is one question at a time. Keeps the last no.
    question: Arc<tokio::sync::Mutex<Option<(u64, Refused)>>>,
}

impl Asking {
    /// Ends an open question, and allows no further one.
    pub(crate) fn stop(&self) {
        self.stop.send_replace(true);
    }

    pub(crate) fn stopped(&self) -> bool {
        *self.stop.borrow()
    }

    /// Turns true when this is stopped.
    pub(crate) fn watch(&self) -> watch::Receiver<bool> {
        self.stop.subscribe()
    }

    /// Waits until no other question is open. Hold the turn while a person is asked, and end it
    /// with `Question::settle`.
    pub(crate) async fn take_turn(&self) -> Question {
        let seen = self.answered.load(Ordering::SeqCst);
        Question {
            seen,
            answered: Arc::clone(&self.answered),
            last: Arc::clone(&self.question).lock_owned().await,
        }
    }
}

/// The turn to ask a person. Nobody else of the same asker asks while it is held.
pub(crate) struct Question {
    seen: u64,
    answered: Arc<AtomicU64>,
    last: OwnedMutexGuard<Option<(u64, Refused)>>,
}

impl Question {
    /// How this very question ended without an allow while the call waited for its turn. The call
    /// is told the same and does not ask again. Questions are counted rather than timed, so a
    /// clock that stands still cannot make a later call look like one that waited.
    pub(crate) fn ended_meanwhile(&self, asked: Asked<'_>) -> Option<&ServiceError> {
        self.last
            .as_ref()
            .filter(|(number, no)| *number > self.seen && no.is_the_same_as(asked))
            .map(|(_, no)| no.told())
    }

    /// Ends the turn. What did not end in an allow is kept, for the calls that waited.
    pub(crate) fn settle(mut self, no: Option<Refused>) {
        let number = self.answered.fetch_add(1, Ordering::SeqCst) + 1;
        *self.last = no.map(|no| (number, no));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirno_contracts::{ConnectionId, ErrorCode, GrantAction, TableRef};

    /// A question about one table, which a test can borrow as what is asked.
    struct Ask {
        connection: ConnectionId,
        actions: Vec<GrantAction>,
        tables: Vec<TableRef>,
    }

    impl Ask {
        fn on(table: &str) -> Self {
            Self {
                connection: ConnectionId::from("con_1"),
                actions: vec![GrantAction::RunQuery],
                tables: vec![TableRef {
                    schema: String::new(),
                    name: table.to_owned(),
                }],
            }
        }

        fn asked(&self) -> Asked<'_> {
            Asked::new(&self.connection, &self.actions, &self.tables)
        }

        fn no(&self) -> Refused {
            Refused::new(
                self.asked(),
                ServiceError::new(ErrorCode::PermissionDenied, "told"),
            )
        }
    }

    #[tokio::test]
    async fn a_no_settles_the_call_that_waited_for_it() {
        let asking = Asking::default();
        let first = asking.take_turn().await;
        let waiting = asking.take_turn();
        tokio::pin!(waiting);
        assert!(futures_poll_pending(waiting.as_mut()));
        first.settle(Some(Ask::on("events").no()));
        let second = waiting.await;
        assert!(second.ended_meanwhile(Ask::on("events").asked()).is_some());
        assert!(
            second
                .ended_meanwhile(Ask::on("accounts").asked())
                .is_none()
        );
    }

    #[tokio::test]
    async fn a_call_that_comes_after_may_ask_again() {
        let asking = Asking::default();
        asking
            .take_turn()
            .await
            .settle(Some(Ask::on("events").no()));
        let later = asking.take_turn().await;
        assert!(later.ended_meanwhile(Ask::on("events").asked()).is_none());
    }

    #[tokio::test]
    async fn calls_that_waited_are_told_how_it_ended_and_do_not_ask_again() {
        let asking = Asking::default();
        let first = asking.take_turn().await;
        let waiting = asking.take_turn();
        tokio::pin!(waiting);
        assert!(futures_poll_pending(waiting.as_mut()));
        let ran_out = ServiceError::new(ErrorCode::PermissionDenied, "No one answered in time.");
        first.settle(Some(Refused::new(Ask::on("events").asked(), ran_out)));
        let waited = waiting.await;
        let told = waited.ended_meanwhile(Ask::on("events").asked());
        assert_eq!(
            told.map(|t| t.message.as_str()),
            Some("No one answered in time.")
        );
    }

    #[tokio::test]
    async fn an_allow_leaves_nothing_to_tell_the_calls_that_waited() {
        let asking = Asking::default();
        let first = asking.take_turn().await;
        let waiting = asking.take_turn();
        tokio::pin!(waiting);
        assert!(futures_poll_pending(waiting.as_mut()));
        first.settle(None);
        let waited = waiting.await;
        assert!(waited.ended_meanwhile(Ask::on("events").asked()).is_none());
    }

    fn futures_poll_pending<F: std::future::Future>(future: std::pin::Pin<&mut F>) -> bool {
        use std::task::{Context, Poll, Waker};
        matches!(
            future.poll(&mut Context::from_waker(Waker::noop())),
            Poll::Pending
        )
    }
}
