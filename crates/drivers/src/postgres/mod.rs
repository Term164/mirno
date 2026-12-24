//! PostgreSQL driver.
//!
//! Every statement runs in `BEGIN READ ONLY`, with the session's rules set by `SET LOCAL` inside
//! the transaction, and is always rolled back. For an agent the server's own lock list says which
//! tables the statement used, and rows leave the driver only after it has been compared with the
//! scope. See `docs/server-engines.md` for the design.
//!
//! The one exception is `change::writer`, which writes one approved change with an account of its own.

mod account;
mod catalog;
mod change;
mod code_paths;
mod error;
mod explain;
mod inspect;
mod limits;
mod link;
mod objects;
mod params;
mod run;
mod session;
mod shadow;
mod transport;
mod value;

pub(crate) use change::{check_writer, open_writer};
#[cfg(test)]
pub(crate) use run::IDENTITY_SQL;
pub(crate) use session::connect;
