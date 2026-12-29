//! Database access. Only the service holds sessions. Policy decides which SQL is approved; the
//! drivers hold each session to the scope of its connection and refuse what they cannot check.

mod batching;
mod binding;
mod cells;
mod change;
mod endpoint;
mod error;
mod fingerprint;
mod limits;
mod messages;
mod mysql;
mod net;
mod postgres;
mod session;
mod sqlite;
mod stop;

pub use change::*;
pub use endpoint::*;
pub use error::{DriverError, FailureCategory};
pub use fingerprint::is_other_on_same_server;
pub use net::{HostKey, is_loopback, probe_host_key};
pub use session::*;
