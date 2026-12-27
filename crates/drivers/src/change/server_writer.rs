//! The life of one write on an engine behind a server: apply once, then commit once, and undo
//! everything when anything else happens. What is sent to the server is up to the engine.

use super::common::{Commit, ended_early, took_too_long};
use super::{ChangeSet, ChangeWriter, CommitOutcome, NotApplied, WriteLimits};
use crate::limits::{LAST_ANSWER_MS, SERVER_STOP_GRACE_MS};
use async_trait::async_trait;
use std::time::Duration;
use tokio::time::timeout;

/// How long to wait for the answer to a rollback. Without one the connection is dropped, and the
/// server undoes everything then.
const ROLL_BACK_MS: u64 = 5_000;

#[async_trait]
pub(crate) trait Server: Send + Sync + 'static {
    /// The connection of this one change. Dropping it ends it.
    type Link: Send + 'static;

    /// Opens the transaction, writes every row and reads it back. The transaction stays open.
    async fn write(&self, link: &mut Self::Link) -> Result<ChangeSet, NotApplied>;
    /// Nothing depends on the answer.
    async fn roll_back(link: &mut Self::Link);
    /// Drops a connection that did not answer in time, and stops what it still runs.
    async fn give_up(&self, link: Self::Link);
    fn is_open(link: &Self::Link) -> bool;
    async fn commit(link: Self::Link) -> CommitOutcome;
}

pub(crate) struct ServerWriter<S: Server> {
    server: S,
    limits: WriteLimits,
    /// Taken away once the change failed or its commit was asked for.
    link: Option<S::Link>,
    /// Every row is as the set says, and the transaction is open.
    applied: bool,
    commit: Commit,
}

impl<S: Server> ServerWriter<S> {
    pub fn new(server: S, link: S::Link, limits: WriteLimits) -> Self {
        Self {
            server,
            limits,
            link: Some(link),
            applied: false,
            commit: Commit::default(),
        }
    }
}

#[async_trait]
impl<S: Server> ChangeWriter for ServerWriter<S> {
    async fn apply(&mut self) -> Result<ChangeSet, NotApplied> {
        if self.applied {
            return Err(ended_early().into());
        }
        let mut link = self.link.take().ok_or_else(ended_early)?;
        let limit = self.limits.write + Duration::from_millis(SERVER_STOP_GRACE_MS);
        match timeout(limit, self.server.write(&mut link)).await {
            Ok(Ok(made)) => {
                self.link = Some(link);
                self.applied = true;
                Ok(made)
            }
            Ok(Err(why)) => {
                // The locks go at once. If this is not answered, they go with the connection.
                let wait = Duration::from_millis(ROLL_BACK_MS);
                let _ = timeout(wait, S::roll_back(&mut link)).await;
                Err(why)
            }
            Err(_) => {
                self.server.give_up(link).await;
                Err(took_too_long().into())
            }
        }
    }

    async fn commit(&mut self) -> CommitOutcome {
        let link = match self.link.take() {
            // Nothing was sent, so the server undid the change when the connection ended.
            Some(link) if self.applied && S::is_open(&link) => link,
            _ => return CommitOutcome::NotCommitted(ended_early()),
        };
        let longest = self.limits.commit + Duration::from_millis(LAST_ANSWER_MS);
        self.commit
            .ask(S::commit(link), self.limits.commit, longest)
            .await
    }

    async fn last_answer(mut self: Box<Self>) -> CommitOutcome {
        self.commit.last_answer().await
    }
}
