//! Deterministic synthetic data. Everything here is fictional.
//!
//! The logical dataset lives in [`dataset`]. [`sqlite`] writes it to files, and [`servers`] renders
//! the same rows for disposable PostgreSQL and MySQL servers.

pub mod clock;
mod connections;
pub mod dataset;
mod rng;
#[cfg(feature = "servers")]
pub mod servers;
pub mod sqlite;

pub use clock::{PRODUCTION_WEEKLY_SIGNUPS, WeeklySignup, clock_now, dump_snapshot_at};
pub use connections::{
    ACTIVITY_CONNECTION, FixtureConnection, PROJECT_HARBOR, PROJECT_LUMEN, connections, projects,
};
#[cfg(feature = "servers")]
pub use servers::{FixtureServer, Login, Servers, write_server_files};
pub use sqlite::{
    ACTIVITY_SAMPLE_ROWS, FIXTURE_APPLICATION_ID, FIXTURE_VERSION, add_activity_samples,
    build_sqlite, path_for, reset_sqlite,
};
