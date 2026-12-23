//! Where the tools get their targets and results.

use crate::payload::ResultView;
use mirno_contracts::{Dialect, ErrorCode, ServiceError, ViewTarget};

/// One database target an agent may be told about.
#[derive(Debug, Clone)]
pub struct Target {
    /// Synthetic data, which every answer has to say.
    pub sample: bool,
    pub connection_id: String,
    pub dialect: Dialect,
    pub view: ViewTarget,
}

/// A source of targets and results. It decides what an agent can see. The tools above it only
/// check arguments and shape the answer, so they are the same for every source.
pub trait Backend: std::fmt::Debug + Send + Sync {
    /// Told to the host when it connects.
    fn instructions(&self) -> &'static str;

    /// Handles that can be named in advance. Empty when results only come from earlier calls.
    fn known_results(&self) -> &[&str];

    /// # Errors
    /// The reason no target can be listed.
    fn targets(&self) -> Result<Vec<Target>, ServiceError>;

    /// The model sees everything in the result but its rows. Values a person typed into the
    /// statement do not belong in it.
    ///
    /// # Errors
    /// The reason this result cannot be shown.
    fn result(&self, handle: &str) -> Result<ResultView, ServiceError>;
}

/// The desktop app is the only source of real data, and this build cannot reach it.
#[derive(Debug, Clone, Copy)]
pub struct Offline;

fn app_not_running() -> ServiceError {
    ServiceError::new(
        ErrorCode::AppNotRunning,
        "Mirno is not running. Open Mirno, then try again.",
    )
}

impl Backend for Offline {
    fn instructions(&self) -> &'static str {
        "Mirno tools need the Mirno desktop app. Open Mirno, then try again."
    }

    fn known_results(&self) -> &[&str] {
        &[]
    }

    fn targets(&self) -> Result<Vec<Target>, ServiceError> {
        Err(app_not_running())
    }

    fn result(&self, _handle: &str) -> Result<ResultView, ServiceError> {
        Err(app_not_running())
    }
}
