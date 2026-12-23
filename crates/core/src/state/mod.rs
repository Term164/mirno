//! What the service remembers while it runs.
//!
//! Every part owns its lock and hands out copies. The state behind a lock is never reachable
//! from outside: a synchronous lock is taken inside a method and let go before it returns, so it
//! cannot be held across an await.
//!
//! Some work must run one at a time across awaits. Each of those has a method that returns a
//! [`Serial`], which says what is being held and lets go when dropped. They are the only async
//! locks of the service. Who holds one may wait only for one further down this list, so two of them
//! can never wait for each other.
//!
//! 1. `Clients::begin_pairing`: a person is asked whether to pair a program. Never waits.
//! 2. `Clients::change_list`: the list of paired programs changes.
//! 3. `Asking::take_turn`: a person is asked for access. One per turn or connection.
//! 4. `SetupState::serial`: a connection or project is saved, removed or changed.
//! 5. `TurnCtx::store_in_order`: a message is written.
//! 6. `Providers`: a program is looked at.
//!
//! `Service::choosing_program` and `ChangesState::begin_asking` are only tried, never waited for. The metadata session of a
//! connection is taken last.

mod asking;
mod clients;
mod connections;
mod grant_deadlines;
mod pending_access;
mod private_values;
mod providers;
mod queries;
mod refusals;
mod turns;
mod views;

pub(crate) use asking::{Asking, Question};
pub(crate) use clients::{Clients, PairedSession};
pub(crate) use connections::Connections;
pub(crate) use grant_deadlines::GrantDeadlines;
pub(crate) use pending_access::{AccessAnswer, PendingAccess};
pub(crate) use private_values::PrivateValues;
pub(crate) use providers::Providers;
pub(crate) use queries::{ActiveQueries, ActiveQuery};
pub(crate) use refusals::{Asked, Refusals, Refused};
pub(crate) use turns::{TurnCtx, Turns};
pub(crate) use views::{Shown, Views};

/// One piece of work that runs alone, held until this is dropped.
#[must_use = "the work is only alone while this is held"]
pub(crate) struct Serial<'a> {
    _held: tokio::sync::MutexGuard<'a, ()>,
}

impl<'a> Serial<'a> {
    pub(crate) async fn wait_for(lock: &'a tokio::sync::Mutex<()>) -> Self {
        Self {
            _held: lock.lock().await,
        }
    }

    /// `None` when another one is running.
    pub(crate) fn try_take(lock: &'a tokio::sync::Mutex<()>) -> Option<Self> {
        lock.try_lock().ok().map(|_held| Self { _held })
    }
}
