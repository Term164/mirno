//! What a person reads when a statement ends early, or when the session is gone.
//!
//! Each engine notices a stop in its own way: PostgreSQL by a flag its supervisor reads, MySQL by
//! a kill on a second connection, SQLite by an interrupt of its own call. They share only the
//! reasons and the sentences, so one wording cannot drift from another.

use crate::DriverError;
use mirno_contracts::ErrorCode;
use std::sync::atomic::{AtomicU8, Ordering};

/// Why a job ends before its result is complete.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub(crate) enum Stop {
    /// The caller asked to cancel.
    Cancel = 1,
    /// The deadline passed.
    Timeout = 2,
    /// The caller stopped waiting.
    Abandoned = 3,
    /// Nobody reads the result any more.
    ReceiverGone = 4,
    /// The session is being closed.
    Shutdown = 5,
}

/// The reason a job is being stopped, shared between threads. A reason is recorded once and the
/// first one wins, so a cancel that races a deadline is reported as whichever came first.
pub(crate) struct StopCell(AtomicU8);

/// The value of a cell that holds no reason.
const NO_REASON: u8 = 0;

impl StopCell {
    pub(crate) fn new() -> Self {
        Self(AtomicU8::new(NO_REASON))
    }

    pub(crate) fn get(&self) -> Option<Stop> {
        Stop::from_raw(self.0.load(Ordering::SeqCst))
    }

    /// Records `stop` unless a reason is already held.
    pub(crate) fn record(&self, stop: Stop) {
        let _ = self
            .0
            .compare_exchange(NO_REASON, stop as u8, Ordering::SeqCst, Ordering::SeqCst);
    }

    /// Records `stop` over whatever is held. Only for the end of a session, which outranks any
    /// reason a job had.
    pub(crate) fn overwrite(&self, stop: Stop) {
        self.0.store(stop as u8, Ordering::SeqCst);
    }

    pub(crate) fn clear(&self) {
        self.0.store(NO_REASON, Ordering::SeqCst);
    }
}

/// What did not stop in time, as the sentence names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Peer {
    Server,
    Engine,
}

impl Peer {
    fn noun(self) -> &'static str {
        match self {
            Self::Server => "the server",
            Self::Engine => "the database engine",
        }
    }
}

impl Stop {
    fn from_raw(raw: u8) -> Option<Self> {
        match raw {
            1 => Some(Self::Cancel),
            2 => Some(Self::Timeout),
            3 => Some(Self::Abandoned),
            4 => Some(Self::ReceiverGone),
            5 => Some(Self::Shutdown),
            _ => None,
        }
    }

    /// The error of a job that was stopped for this reason.
    pub(crate) fn error(self) -> DriverError {
        match self {
            Self::Cancel | Self::Abandoned => cancelled(),
            Self::ReceiverGone => not_wanted(),
            Self::Timeout => timed_out(),
            Self::Shutdown => closed(),
        }
    }

    /// The error of a job whose stop was not obeyed in time, so that the connection was closed.
    pub(crate) fn not_obeyed(self, peer: Peer) -> DriverError {
        let noun = peer.noun();
        match self {
            Self::Cancel | Self::Abandoned => DriverError::new(
                ErrorCode::Cancelled,
                format!(
                    "The query was cancelled, but {noun} did not stop in time, so the connection was closed."
                ),
            ),
            Self::ReceiverGone => DriverError::new(
                ErrorCode::Cancelled,
                format!(
                    "The result is no longer wanted, and {noun} did not stop in time, so the connection was closed."
                ),
            ),
            Self::Timeout => DriverError::new(
                ErrorCode::TimedOut,
                format!(
                    "The query took longer than the time allowed and {noun} did not stop in time, so the connection was closed."
                ),
            ),
            Self::Shutdown => return closed(),
        }
        .session_lost()
    }
}

/// The server did not stop a statement that nobody asked to stop.
pub(crate) fn not_stopped(peer: Peer) -> DriverError {
    let who = match peer {
        Peer::Server => "The server",
        Peer::Engine => "The database engine",
    };
    DriverError::new(
        ErrorCode::DatabaseError,
        format!("{who} did not stop the statement in time, so the connection was closed."),
    )
    .session_lost()
}

pub(crate) fn cancelled() -> DriverError {
    DriverError::new(ErrorCode::Cancelled, "The query was cancelled.")
}

pub(crate) fn not_wanted() -> DriverError {
    DriverError::new(ErrorCode::Cancelled, "The result is no longer wanted.")
}

/// A statement the server stopped without saying who asked.
pub(crate) fn interrupted() -> DriverError {
    DriverError::new(ErrorCode::Cancelled, "The query was interrupted.")
}

pub(crate) fn timed_out() -> DriverError {
    DriverError::new(
        ErrorCode::TimedOut,
        "The query took longer than the time allowed and was stopped.",
    )
}

/// The session was closed, or its worker is gone.
pub(crate) fn closed() -> DriverError {
    DriverError::new(
        ErrorCode::Disconnected,
        "The database connection is closed.",
    )
    .session_lost()
}

/// The network connection broke while a call was in flight.
pub(crate) fn lost() -> DriverError {
    DriverError::new(
        ErrorCode::Disconnected,
        "The connection to the server was lost.",
    )
    .session_lost()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_reason_is_held_and_read_back() {
        let cell = StopCell::new();
        assert_eq!(cell.get(), None);
        for stop in [
            Stop::Cancel,
            Stop::Timeout,
            Stop::Abandoned,
            Stop::ReceiverGone,
            Stop::Shutdown,
        ] {
            cell.clear();
            cell.record(stop);
            assert_eq!(cell.get(), Some(stop));
        }
        cell.clear();
        assert_eq!(cell.get(), None);
    }

    #[test]
    fn the_first_reason_wins_unless_the_session_ends() {
        let cell = StopCell::new();
        cell.record(Stop::Timeout);
        cell.record(Stop::Cancel);
        assert_eq!(cell.get(), Some(Stop::Timeout));
        cell.overwrite(Stop::Shutdown);
        assert_eq!(cell.get(), Some(Stop::Shutdown));
    }

    #[test]
    fn each_reason_keeps_its_code_and_its_state() {
        let cases = [
            (Stop::Cancel, ErrorCode::Cancelled, false),
            (Stop::Abandoned, ErrorCode::Cancelled, false),
            (Stop::ReceiverGone, ErrorCode::Cancelled, false),
            (Stop::Timeout, ErrorCode::TimedOut, false),
            (Stop::Shutdown, ErrorCode::Disconnected, true),
        ];
        for (stop, code, lost) in cases {
            let error = stop.error();
            assert_eq!((error.code, error.session_lost), (code, lost), "{stop:?}");
        }
    }

    #[test]
    fn a_stop_that_was_not_obeyed_closes_the_connection() {
        for peer in [Peer::Server, Peer::Engine] {
            for stop in [Stop::Cancel, Stop::ReceiverGone, Stop::Timeout] {
                let error = stop.not_obeyed(peer);
                assert!(error.session_lost, "{stop:?}");
                assert!(error.message.contains("did not stop in time"));
            }
        }
        assert!(
            Stop::Timeout
                .not_obeyed(Peer::Engine)
                .message
                .contains("the database engine")
        );
        assert!(not_stopped(Peer::Server).message.starts_with("The server"));
    }
}
