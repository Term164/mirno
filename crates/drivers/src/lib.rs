//! Database access. Only the service holds sessions; nothing here decides policy.

mod error;
mod session;
mod sqlite;

pub use error::DriverError;
pub use session::*;
