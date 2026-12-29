//! Database sessions: opening, lending and keeping them for reuse.

use super::{ConnRuntime, replaced::is_new_copy};
use crate::{
    Service,
    util::{Guard, not_found},
};
use mirno_contracts::{
    ArtifactId, ConnectionId, ErrorCode, NextAction, ServiceError, defaults::SessionLimits,
};
use mirno_drivers::{ServerIdentity, Session, SessionRole};
use std::{sync::Arc, time::Duration};
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};
use tokio::time::Instant;

/// A session kept for reuse.
pub(crate) struct Held {
    session: Box<dyn Session>,
    opened: Instant,
    used: Instant,
}

/// What a session of the person is kept for. Reads of the same one wait for each other.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(crate) enum Pin {
    Tab(ArtifactId),
    /// The rows a person walks along, which belong to no tab with SQL.
    Following,
}

pub(crate) type Pinned = Arc<AsyncMutex<Option<Held>>>;

impl ConnRuntime {
    pub(crate) fn drop_sessions(&self) {
        self.idle_agents.guard().clear();
        self.consoles.guard().clear();
    }

    /// Whether a session that finished its work may be kept. Asked under the lock of the place it
    /// goes to, so a disconnect that empties that place afterwards still finds it.
    ///
    /// A database that new copies replace gets none: an open session would stop its server from
    /// dropping it, and a new one always reaches the copy that is there now.
    pub(super) fn keeps_sessions(&self) -> bool {
        !self.follows_replaced() && !self.is_retired() && !self.state.guard().manually_disconnected
    }

    /// Closes tab sessions nobody used for a while, and the longest unused ones above the limit.
    /// A session at work holds its slot and is passed over.
    pub(crate) fn close_unused_consoles(&self, limits: &SessionLimits) {
        let idle = Duration::from_millis(limits.console_idle_ms);
        let mut consoles = self.consoles.guard();
        let mut waiting: Vec<(Instant, Pin)> = Vec::new();
        consoles.retain(|pin, slot| {
            // Someone works with this slot, or is about to.
            if Arc::strong_count(slot) > 1 {
                return true;
            }
            let Ok(held) = slot.try_lock() else {
                return true;
            };
            let Some(held) = held.as_ref() else {
                return false;
            };
            if held.used.elapsed() >= idle {
                return false;
            }
            waiting.push((held.used, pin.clone()));
            true
        });
        waiting.sort_unstable_by_key(|(used, _)| *used);
        let surplus = waiting.len().saturating_sub(limits.consoles_max);
        for (_, pin) in waiting.into_iter().take(surplus) {
            consoles.remove(&pin);
        }
    }
}

/// A borrowed session. Dropping it without `release` discards the session.
pub(crate) struct Lease {
    held: Option<Held>,
    rt: Arc<ConnRuntime>,
    /// The tab's own slot. An agent session goes back to the pool.
    slot: Option<OwnedMutexGuard<Option<Held>>>,
}

impl Lease {
    pub(crate) fn session(&mut self) -> &mut Box<dyn Session> {
        #[expect(
            clippy::expect_used,
            reason = "the session is only taken by release or drop"
        )]
        &mut self.held.as_mut().expect("lease holds a session").session
    }

    /// Returns a clean session for reuse. Anything uncertain must be dropped instead.
    pub(crate) fn release(mut self) {
        let Some(mut held) = self.held.take() else {
            return;
        };
        held.used = Instant::now();
        if let Some(slot) = &mut self.slot {
            if self.rt.keeps_sessions() {
                **slot = Some(held);
            }
            return;
        }
        let mut idle = self.rt.idle_agents.guard();
        if idle.len() < self.rt.max_idle && self.rt.keeps_sessions() {
            idle.push(held);
        }
    }
}

impl Service {
    pub(crate) fn runtime(&self, id: &ConnectionId) -> Result<Arc<ConnRuntime>, ServiceError> {
        if let Some(rt) = self.connections.get(id) {
            return Ok(rt);
        }
        if self.setup.is_removed(id) {
            return Err(ServiceError::new(
                ErrorCode::TargetChanged,
                "This connection was removed. Copy the query to another connection to run it.",
            )
            .with_action(NextAction::CopyToCurrentRevision));
        }
        Err(not_found("connection"))
    }

    pub(crate) async fn open_db_session(
        &self,
        rt: &Arc<ConnRuntime>,
        role: SessionRole,
    ) -> Result<Box<dyn Session>, ServiceError> {
        if rt.state.guard().manually_disconnected {
            return Err(ServiceError::new(
                ErrorCode::Disconnected,
                format!("{} is disconnected.", rt.name()),
            )
            .with_action(NextAction::Reconnect));
        }
        if rt.is_retired() {
            return Err(rt.retired_error());
        }
        if let Some(missing) = rt.missing_secret() {
            return Err(missing);
        }
        let timeout = self.connector.connect_limit(&rt.seed.endpoint);
        let session = match tokio::time::timeout(
            timeout,
            self.connector
                .connect(&rt.seed.endpoint, &rt.seed.credentials, role),
        )
        .await
        {
            Ok(Ok(session)) => session,
            Ok(Err(error)) => return Err(error.into()),
            Err(_) => {
                return Err(ServiceError::new(
                    ErrorCode::ConnectionFailed,
                    format!("{} did not answer in time.", rt.name()),
                )
                .with_action(NextAction::Retry));
            }
        };
        // The connection may have been replaced while the server answered. A session opened for
        // the old configuration is discarded, never handed out.
        if rt.is_retired() {
            return Err(rt.retired_error());
        }
        self.check_identity(rt, role, session.identity()).await?;
        rt.state.guard().capabilities = self.with_changes(rt, session.capabilities());
        Ok(session)
    }

    /// First contact records the fingerprint. Later contact must match it.
    async fn check_identity(
        &self,
        rt: &Arc<ConnRuntime>,
        role: SessionRole,
        identity: &ServerIdentity,
    ) -> Result<(), ServiceError> {
        let fingerprint = identity.fingerprint.clone();
        let known = rt.expected_identity.guard().clone();
        let same = match known {
            Some(known) if known == fingerprint => true,
            Some(known) if is_new_copy(&known, identity, &rt.seed.database) => {
                if !rt.follows_replaced() {
                    return Err(ServiceError::new(
                        ErrorCode::IdentityMismatch,
                        format!(
                            "{} was dropped and created again on the server. Execution is blocked until you accept the new copy in the connection settings.",
                            rt.name()
                        ),
                    )
                    .with_action(NextAction::OpenConnectionSettings));
                }
                let used = self.use_new_copy(rt, &known, &fingerprint).await?;
                if used && role == SessionRole::AgentReader {
                    return Err(rt.replaced_error());
                }
                used
            }
            Some(_) => false,
            None => {
                let (id, revision, seen) = (rt.id().clone(), rt.revision(), fingerprint.clone());
                let learned = self
                    .db(move |db| db.learn_identity(&id, revision, &seen))
                    .await?;
                if !learned && rt.is_retired() {
                    return Err(rt.retired_error());
                }
                if learned {
                    // Only what is saved counts as known, so a failed write is tried again.
                    *rt.expected_identity.guard() = Some(fingerprint);
                }
                learned
            }
        };
        if !same {
            return Err(ServiceError::new(
                ErrorCode::IdentityMismatch,
                format!(
                    "{} is no longer the database Mirno connected to before. Execution is blocked.",
                    rt.name()
                ),
            )
            .with_action(NextAction::OpenConnectionSettings));
        }
        Ok(())
    }

    /// Checks out a session for a query, with the database behind it verified. Console sessions
    /// are pinned to what they are for; agent sessions come from a pool of clean idle sessions.
    pub(crate) async fn lease(
        &self,
        rt: &Arc<ConnRuntime>,
        role: SessionRole,
        pin: Option<Pin>,
    ) -> Result<Lease, ServiceError> {
        if rt.is_retired() {
            return Err(rt.retired_error());
        }
        let (reused, slot) = match (role, pin) {
            (SessionRole::Console, Some(pin)) => {
                rt.close_unused_consoles(&self.limits.sessions);
                let slot = {
                    let mut consoles = rt.consoles.guard();
                    consoles.entry(pin).or_default().clone()
                };
                let mut guard = slot.lock_owned().await;
                (guard.take(), Some(guard))
            }
            _ => {
                let max_age = Duration::from_millis(self.limits.sessions.agent_max_age_ms);
                let mut idle = rt.idle_agents.guard();
                idle.retain(|held| held.opened.elapsed() < max_age);
                (idle.pop(), None)
            }
        };
        let held = match reused {
            Some(held) => self.still_good(held).await,
            None => None,
        };
        let held = match held {
            Some(held) => held,
            None => {
                let session = self.open_db_session(rt, role).await?;
                let now = Instant::now();
                Held {
                    session,
                    opened: now,
                    used: now,
                }
            }
        };
        Ok(Lease {
            held: Some(held),
            rt: Arc::clone(rt),
            slot,
        })
    }

    /// The session when it still answers for the same database. The server may have closed it
    /// while it was idle. Then a new one is opened, and that is checked against the known database.
    async fn still_good(&self, mut held: Held) -> Option<Held> {
        let limit = Duration::from_millis(self.limits.metadata.timeout_ms);
        match tokio::time::timeout(limit, held.session.verify_identity()).await {
            Ok(Ok(())) => Some(held),
            _ => None,
        }
    }
}
