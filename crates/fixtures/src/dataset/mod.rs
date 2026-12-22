//! The logical dataset, independent of any database engine.
//!
//! Writers for SQLite (and later PostgreSQL and MySQL) render these rows. Nothing here
//! touches a database, the wall clock or a global random source.

pub mod harbor;
pub mod lumen;

pub use harbor::Harbor;
pub use lumen::Lumen;

/// The rows behind one connection.
#[derive(Debug, Clone, PartialEq)]
pub enum Dataset {
    Lumen(Box<Lumen>),
    Harbor(Box<Harbor>),
}

/// Formats an instant the way every engine stores it in the fixture: UTC, second precision.
#[must_use]
pub fn format_utc(value: chrono::DateTime<chrono::Utc>) -> String {
    value.format("%Y-%m-%dT%H:%M:%SZ").to_string()
}
