//! Database access. Only the service holds sessions; nothing here decides policy.

mod endpoint;
mod error;
mod mysql;
mod net;
mod postgres;
mod session;
mod sqlite;

pub use endpoint::*;
pub use error::{DriverError, FailureCategory};
pub use net::{HostKey, probe_host_key};
pub use session::*;
