//! A database that was dropped and created again, such as a dump that is made anew each day.
//!
//! PostgreSQL gives the new copy another number, so Mirno takes it for another database and stops.
//! A person can say for one connection that new copies are used. Then a copy counts as that database
//! when the server, its role and the name are the same. Nothing else about the check is relaxed.

use super::ConnRuntime;
use crate::{
    Service,
    audit::Outcome,
    util::{Guard, stamp},
};
use mirno_contracts::{Dialect, ErrorCode, NextAction, ServiceError};
use mirno_drivers::{ServerIdentity, is_other_on_same_server};
use mirno_policy::EnvironmentRules;

/// Whether `now` has the name of the known database on the same server, and is another one.
pub(crate) fn is_new_copy(known: &str, now: &ServerIdentity, database: &str) -> bool {
    now.database == database && is_other_on_same_server(known, &now.fingerprint)
}

/// Whether a person may choose to use new copies of such a database.
pub(crate) fn may_follow(dialect: Dialect, rules: &EnvironmentRules) -> bool {
    dialect == Dialect::Postgres && rules.may_follow_replaced
}

impl ConnRuntime {
    /// The environment is asked again here, so no stored setting can relax the check on production.
    pub(crate) fn follows_replaced(&self) -> bool {
        self.user.as_ref().is_some_and(|user| user.follows_replaced)
            && may_follow(self.seed.dialect, &self.rules())
    }

    /// How many copies took the place of the first one since Mirno started.
    pub(crate) fn copies(&self) -> u32 {
        self.state.guard().copies
    }

    /// What an agent or a program is told when its read was checked against an older copy.
    pub(crate) fn replaced_error(&self) -> ServiceError {
        ServiceError::new(
            ErrorCode::TargetChanged,
            format!(
                "A new copy has taken the place of {}, so this did not run. Access given for the old copy has ended. Try again.",
                self.name()
            ),
        )
        .with_action(NextAction::Retry)
    }
}

impl Service {
    /// Puts a new copy in the place of the known database. False when something else was faster.
    ///
    /// Access ends, because a person gave it for the old copy, and so do open questions about it.
    /// A change that was looked at on the
    /// old one, and its way back, name that one and are refused on the new one.
    pub(super) async fn use_new_copy(
        &self,
        rt: &ConnRuntime,
        known: &str,
        now: &str,
    ) -> Result<bool, ServiceError> {
        let (id, revision) = (rt.id().clone(), rt.revision());
        let (old, new) = (known.to_owned(), now.to_owned());
        let at = stamp(self.clock.now());
        let ended_at = at.clone();
        // Both or neither: a copy that is known while access to the old one is still open would be
        // read with that access.
        let ended = self
            .db(move |db| {
                db.transaction(|db| {
                    if !db.replace_identity(&id, revision, &old, &new)? {
                        return Ok(None);
                    }
                    // No grant matches this number, so all of them end.
                    db.revoke_stale_grants(&id, u32::MAX, &ended_at).map(Some)
                })
            })
            .await?;
        let Some(ended) = ended else {
            // Another session may have found the same copy a moment earlier.
            return Ok(rt.expected_identity.guard().as_deref() == Some(now));
        };
        {
            let mut state = rt.state.guard();
            state.copies += 1;
            state.replaced_at = Some(at.clone());
            state.catalog = None;
            state.missing = false;
        }
        *rt.expected_identity.guard() = Some(now.to_owned());
        // A yes to a question about the old copy would be taken for one about the new copy.
        self.pending_access
            .deny_on(rt.id(), &rt.replaced_error().message);
        self.stop_ended(ended).await;
        self.record_connection("new-copy", rt, Outcome::DatabaseReplaced)
            .await;
        self.publish_connection(rt).await;
        Ok(true)
    }
}
