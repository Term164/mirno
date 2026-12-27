//! Waiting for a trusted confirmation, which is a native dialog only a person can answer.

use crate::{Question, Service};
use std::time::Duration;

impl Service {
    /// What the person pressed, for as long as an access request may wait. `None` when nobody
    /// pressed anything in time, which is not a no.
    pub(crate) async fn pressed(&self, question: Question) -> Option<bool> {
        let wait = Duration::from_secs(self.grants.access_request_timeout_seconds);
        tokio::time::timeout(wait, self.confirmation.confirm(question))
            .await
            .ok()
    }

    /// Whether the person said yes. Anything else, also no answer, is a refusal.
    pub(crate) async fn confirm(&self, question: Question) -> bool {
        self.pressed(question).await == Some(true)
    }
}
