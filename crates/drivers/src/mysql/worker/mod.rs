//! The task that owns the connection, and the control connection that stops statements.
//!
//! Views over tables the account cannot read are not available to agents. The server will not
//! explain such a view and holds no lock for it, so the tables a statement touches cannot be
//! checked before it runs. A checked statement that uses one is refused with a sentence that
//! says why and what helps. People's own console is not checked this way.
//!
//! Tables that take no lock (some of the server's own information tables) are not in the lock
//! list, so the plan of `EXPLAIN FORMAT=JSON` is read for them: a table node without the
//! statistics of an engine table refuses the statement. See `plan::only_engine_tables`.
//!
//! A statement that does not prepare leaves no lock, so a checked statement gets one fixed
//! answer for it, except for errors that depend on its text alone.
//!
//! What a client can still measure about a checked statement before it is judged:
//!
//! - `EXPLAIN` opens every table the statement names and takes its locks, and the server also
//!   evaluates constant subqueries and constant tables while it plans. A statement that is then
//!   refused can have kept the server busy, and the time and the load show that. The refusal and
//!   the error that replaces a failure do not depend on the data.
//! - The statement is refused by its locks only after `EXPLAIN` has run, so a refusal for a
//!   table outside the scope takes as long as planning that statement takes.
//! - The control connection is closed whenever a call on it did not finish, and the next call
//!   opens a new one. A connection left in the middle of an exchange is never used again.

mod changes;
mod checked;
mod control;
mod lifecycle;
mod statements;
mod streaming;
mod task;

use checked::{Admitted, Check, Checks, Statistics};
use lifecycle::Ctx;
use streaming::{Collected, Delivery};

pub(super) use control::Shared;
pub(super) use task::{Job, JobFlags, Worker};
