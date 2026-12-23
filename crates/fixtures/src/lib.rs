//! Deterministic synthetic data. Everything here is fictional.
//!
//! The logical dataset lives in [`dataset`]. The SQLite writer in [`sqlite`] is one renderer of it;
//! PostgreSQL and MySQL writers can render the same rows later.

pub mod clock;
mod connections;
pub mod dataset;
mod rng;
pub mod sqlite;

pub use clock::{PRODUCTION_WEEKLY_SIGNUPS, WeeklySignup, clock_now, dump_snapshot_at};
pub use connections::{FixtureConnection, PROJECT_HARBOR, PROJECT_LUMEN, connections, projects};
pub use sqlite::{
    ACTIVITY_SAMPLE_ROWS, FIXTURE_APPLICATION_ID, FIXTURE_VERSION, add_activity_samples,
    build_sqlite, path_for, reset_sqlite,
};
