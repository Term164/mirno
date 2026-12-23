//! What every live agent does in the same way for one answer: how its text is cut into
//! paragraphs, and how a turn ends.

use super::{process::Running, trouble::failed};
use crate::ProviderEvent;
use mirno_contracts::{ServiceError, TurnOutcome};
use tokio::sync::{mpsc, watch};

/// Text that arrives in parts, with a sign where a new paragraph begins.
#[derive(Default)]
pub(crate) struct Speech {
    spoke: bool,
}

impl Speech {
    pub(crate) fn text(&mut self, text: String) -> String {
        self.spoke = true;
        text
    }

    /// A whole part, after a blank line unless it is the first.
    pub(crate) fn part(&mut self, text: &str) -> String {
        let gap = self.paragraph().unwrap_or_default();
        gap + &self.text(text.to_owned())
    }

    /// A blank line between two paragraphs, and nothing before the first one.
    pub(crate) fn paragraph(&self) -> Option<String> {
        self.spoke.then(|| "\n\n".to_owned())
    }
}

/// Passes text on to the person.
///
/// # Errors
/// Returns a sentence when nobody listens any more, so that nothing is answered in vain.
pub(super) async fn say(
    events: &mpsc::Sender<ProviderEvent>,
    text: String,
) -> Result<(), ServiceError> {
    events
        .send(ProviderEvent::Text(text))
        .await
        .map_err(|_| failed("The conversation has ended."))
}

/// How the work of a turn ended.
pub(super) enum End {
    /// The program ended it, with an answer or with its own error.
    Finished(Result<(), ServiceError>),
    Stopped,
}

/// Runs `work` until it ends or a stop comes. `work` gives `Err` when the program broke a rule
/// or broke down, and `Ok` with its own outcome when it ended by itself.
pub(super) async fn until_stopped(
    mut stop: watch::Receiver<bool>,
    work: impl Future<Output = Result<Result<(), ServiceError>, ServiceError>>,
) -> Result<End, ServiceError> {
    tokio::select! {
        // A service that has gone away counts as a stop.
        _ = stop.wait_for(|stopped| *stopped) => Ok(End::Stopped),
        result = work => result.map(End::Finished),
    }
}

/// Lets a program that ended by itself leave, and ends one that did not. What is left of its
/// group goes in both cases. What carries the calls of the program has to be ended before this, so
/// that nothing is read while the program takes its time to leave.
pub(super) async fn conclude(
    end: Result<End, ServiceError>,
    running: Running,
) -> Result<TurnOutcome, ServiceError> {
    let mut running = running;
    if matches!(end, Ok(End::Finished(_))) {
        running.finish().await;
    } else {
        running.end().await;
    }
    match end? {
        End::Stopped => Ok(TurnOutcome::Stopped),
        End::Finished(outcome) => outcome.map(|()| TurnOutcome::Completed),
    }
}
