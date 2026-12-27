//! PostgreSQL driver.
//!
//! Every statement runs in `BEGIN READ ONLY`, with the session's rules set by `SET LOCAL` inside
//! the transaction, and is always rolled back. For an agent the server's own lock list says which
//! tables the statement used, and rows leave the driver only after it has been compared with the
//! scope. See `docs/server-engines.md` for the design.
//!
//! There are two exceptions. `change::writer` writes one approved change with an account of its own.
//! `new_account` makes the accounts of a connection when a person asks for it as they save.

mod account;
mod catalog;
mod change;
mod code_paths;
mod error;
mod explain;
mod inspect;
mod limits;
mod link;
mod new_account;
mod objects;
mod params;
mod run;
mod session;
mod shadow;
mod transport;
mod value;

pub(crate) use change::{check_writer, open_writer};
pub(crate) use new_account::run as run_account_statements;
#[cfg(test)]
pub(crate) use run::IDENTITY_SQL;
pub(crate) use session::connect;
