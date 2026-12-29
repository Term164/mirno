//! Which live grants cover what an actor wants.

use super::{Authorization, Coverage, Wanted};
use crate::{
    Service,
    audit::{AllowedBy, Audit, AuditKind, Outcome},
    runtime::ConnRuntime,
    util::{not_found, stamp, store_error},
};
use chrono::{DateTime, Utc};
use mirno_contracts::{
    AccessRequest, Actor, ErrorCode, Grant, GrantAction, GrantId, NextAction, ServiceError,
    TableRef,
};
use std::{slice, sync::Arc, time::Duration};

/// The two clocks at one instant. The wall clock can be set back, the monotonic one cannot.
#[derive(Clone, Copy)]
struct Moment {
    wall: DateTime<Utc>,
    monotonic: tokio::time::Instant,
}

/// Why a grant ends before its time.
#[derive(Clone, Copy)]
pub(crate) enum Ended<'a> {
    ByPerson {
        request_id: &'a str,
    },
    /// The connection it was given to is gone.
    WithItsHolder,
}

impl Service {
    pub(crate) async fn check_grants(&self, wanted: Wanted<'_>) -> Result<Coverage, ServiceError> {
        let grants = self.connection_grants(wanted.rt).await?;
        self.evaluate(wanted, &grants)
    }

    /// The grants on this connection that are in force now.
    async fn connection_grants(&self, rt: &ConnRuntime) -> Result<Vec<Grant>, ServiceError> {
        let connection = rt.id().clone();
        let mut grants = self.db(move |db| db.unrevoked_grants(&connection)).await?;
        let moment = self.moment();
        grants.retain(|grant| self.is_live(grant, rt.revision(), moment));
        Ok(grants)
    }

    fn moment(&self) -> Moment {
        Moment {
            wall: self.clock.now(),
            monotonic: tokio::time::Instant::now(),
        }
    }

    /// Whether a grant still allows work on this revision. This is the one rule: every check
    /// asks it. A grant ends when either clock says so, and one without a monotonic deadline is
    /// from an earlier run or unknown, and counts as ended.
    fn is_live(&self, grant: &Grant, revision: u32, at: Moment) -> bool {
        grant.revision == revision
            && !self.grant_deadlines.has_ended(&grant.id, at.monotonic)
            && mirno_policy::grant_in_force(grant, at.wall)
    }

    /// Each action must be covered, for every table and column, by one grant on its own.
    /// Grants are never combined so that one supplies the table and another the action.
    fn evaluate(&self, wanted: Wanted<'_>, grants: &[Grant]) -> Result<Coverage, ServiceError> {
        let mut contributing: Vec<&Grant> = Vec::new();
        let mut run_query: Option<&Grant> = None;
        for action in wanted.actions {
            let covering = grants.iter().find(|g| {
                self.allows(wanted, *action, wanted.columns, slice::from_ref(*g))
                    .is_ok()
            });
            let Some(grant) = covering else {
                return self.why_not(wanted, *action, grants);
            };
            if !contributing.iter().any(|c| c.id == grant.id) {
                contributing.push(grant);
            }
            if *action == GrantAction::RunQuery {
                run_query = Some(grant);
            }
        }
        Ok(Coverage::Covered(self.authorization(
            wanted,
            &contributing,
            run_query,
        )))
    }

    fn allows(
        &self,
        wanted: Wanted<'_>,
        action: GrantAction,
        columns: &[String],
        grants: &[Grant],
    ) -> Result<(), ServiceError> {
        mirno_policy::authorize(
            wanted.actor,
            &wanted.rt.target(),
            action,
            wanted.tables,
            columns,
            grants,
            self.clock.now(),
        )
    }

    /// Tells a definite refusal from a grant that is missing. A denied column is a refusal. A
    /// table outside the grant is a missing grant.
    fn why_not(
        &self,
        wanted: Wanted<'_>,
        action: GrantAction,
        grants: &[Grant],
    ) -> Result<Coverage, ServiceError> {
        let Err(error) = self.allows(wanted, action, wanted.columns, grants) else {
            return Ok(Coverage::Missing);
        };
        match error.code {
            ErrorCode::GrantRequired | ErrorCode::GrantExpired => Ok(Coverage::Missing),
            ErrorCode::PermissionDenied => {
                let tables_are_covered =
                    !wanted.columns.is_empty() && self.allows(wanted, action, &[], grants).is_ok();
                if tables_are_covered {
                    Err(error)
                } else {
                    Ok(Coverage::Missing)
                }
            }
            _ => Err(error),
        }
    }

    /// What the engine must enforce for the grants that contributed: the sum of their limits.
    fn authorization(
        &self,
        wanted: Wanted<'_>,
        contributing: &[&Grant],
        run_query: Option<&Grant>,
    ) -> Authorization {
        let mut denied_columns: Vec<String> = Vec::new();
        for column in contributing.iter().flat_map(|g| &g.denied_columns) {
            if !denied_columns.contains(column) {
                denied_columns.push(column.clone());
            }
        }
        let leaves_device = self.actor_provider(wanted.actor).0;
        Authorization {
            by: AllowedBy::Grants(contributing.iter().map(|g| g.id.clone()).collect()),
            may_share_rows: !leaves_device
                || wanted.actions.contains(&GrantAction::ShareWithProvider),
            may_show_in_host: matches!(wanted.actor, Actor::Agent { .. })
                || wanted.actions.contains(&GrantAction::ShowInHost),
            tables: run_query
                .filter(|g| !g.tables.is_empty())
                .map(|g| g.tables.clone()),
            denied_columns,
            expires_at: contributing
                .iter()
                .filter_map(|g| DateTime::parse_from_rfc3339(&g.expires_at).ok())
                .map(|t| t.with_timezone(&Utc))
                .min(),
            deadline: contributing
                .iter()
                .filter_map(|g| self.grant_deadlines.of(&g.id))
                .min(),
        }
    }

    /// The candidates this actor may see, each checked on its own. Nothing is inferred from an
    /// empty scope: a table-limited grant shows only its tables.
    pub(crate) async fn authorized_tables(
        &self,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        base: &[GrantAction],
        candidates: &[TableRef],
    ) -> Result<Vec<(TableRef, Authorization)>, ServiceError> {
        if matches!(actor, Actor::Person) {
            return Ok(candidates
                .iter()
                .map(|t| (t.clone(), Authorization::person()))
                .collect());
        }
        let actions = self.required_actions(actor, base);
        let grants = self.connection_grants(rt).await?;
        let mut out = Vec::new();
        for table in candidates {
            let wanted = Wanted {
                actor,
                rt,
                actions: &actions,
                tables: slice::from_ref(table),
                columns: &[],
            };
            if let Coverage::Covered(auth) = self.evaluate(wanted, &grants)? {
                out.push((table.clone(), auth));
            }
        }
        Ok(out)
    }

    /// Whether the actor may read the definitions of the whole database. A grant that names tables
    /// says nothing about what else the database holds.
    pub(crate) async fn sees_every_definition(
        &self,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
    ) -> Result<bool, ServiceError> {
        if matches!(actor, Actor::Person) {
            return Ok(true);
        }
        let mut grants = self.connection_grants(rt).await?;
        grants.retain(|grant| grant.tables.is_empty());
        let wanted = Wanted {
            actor,
            rt,
            actions: &self.required_actions(actor, &[GrantAction::ReadMetadata]),
            tables: &[],
            columns: &[],
        };
        Ok(matches!(
            self.evaluate(wanted, &grants)?,
            Coverage::Covered(_)
        ))
    }

    /// Every grant that allowed work must still be live, unexpired and for the current revision.
    pub(crate) async fn grants_still_live(
        &self,
        ids: &[GrantId],
        revision: u32,
    ) -> Result<(), ServiceError> {
        let at = self.moment();
        for id in ids {
            let key = id.clone();
            let grant = self.db(move |db| db.get_grant(&key)).await?;
            if !grant.is_some_and(|g| self.is_live(&g, revision, at)) {
                return Err(ServiceError::new(
                    ErrorCode::PermissionDenied,
                    "Access to this result ended. Ask again to see it.",
                ));
            }
        }
        Ok(())
    }

    pub(crate) async fn end_grant(
        &self,
        id: GrantId,
        why: Ended<'_>,
    ) -> Result<Grant, ServiceError> {
        // It ends here and now, whatever happens to the record of it.
        self.grant_deadlines.end(&id);
        self.queries.stop_under(&id);
        let at = stamp(self.clock.now());
        let grant = self
            .store
            .call_patiently(self.record_patience(), move |db| db.revoke_grant(&id, &at))
            .await
            .map_err(store_error)?
            .ok_or_else(|| not_found("grant"))?;
        let rt = self.runtime(&grant.connection_id).ok();
        let (actor, request_id, allowed_by) = match why {
            Ended::ByPerson { request_id } => (&Actor::Person, request_id, AllowedBy::Person),
            Ended::WithItsHolder => (&grant.actor, "-", AllowedBy::HolderLeft),
        };
        self.record(Audit {
            kind: AuditKind::Grant,
            actor,
            rt: rt.as_deref(),
            request_id,
            allowed_by,
            elapsed: Duration::ZERO,
            rows: None,
            outcome: Outcome::Revoked,
        })
        .await;
        self.publish_grant(&grant).await;
        Ok(grant)
    }

    /// Ends what a connection was given, once it is gone. Its grants name that connection, so
    /// they allow nothing any more even when this fails.
    pub(crate) async fn end_grants_of(&self, actor: Actor) {
        let grants = self.db(move |db| db.unrevoked_grants_of(&actor)).await;
        for grant in grants.unwrap_or_default() {
            if let Err(error) = self.end_grant(grant.id, Ended::WithItsHolder).await {
                tracing::warn!(code = ?error.code, "the end of a grant could not be stored");
            }
        }
    }

    /// How long access lasts when nobody ends it before.
    pub(super) fn grant_lasts(&self) -> Duration {
        let seconds = self
            .grants
            .default_ttl_seconds
            .min(self.grants.maximum_ttl_seconds);
        Duration::from_secs(u64::try_from(seconds).unwrap_or(0))
    }

    /// `known` is the database the access was asked for. Access to one that was replaced since
    /// then is not stored, because it would count for the new one.
    pub(super) async fn create_grant(
        &self,
        request: &AccessRequest,
        rt: &ConnRuntime,
        known: Option<String>,
        denied_columns: Vec<String>,
        allowed_by: AllowedBy,
    ) -> Result<Grant, ServiceError> {
        let now = self.clock.now();
        let lasts = self.grant_lasts();
        let grant = Grant {
            id: GrantId::generate(),
            actor: request.actor.clone(),
            project_id: rt.seed.project_id.clone(),
            connection_id: rt.id().clone(),
            revision: rt.revision(),
            actions: request.actions.clone(),
            tables: request.tables.clone(),
            denied_columns,
            created_at: stamp(now),
            expires_at: stamp(now + lasts),
            revoked_at: None,
        };
        self.grant_deadlines.start(&grant.id, lasts);
        let stored = grant.clone();
        let stored = self
            .db(move |db| db.insert_grant(&stored, known.as_deref()))
            .await?;
        if !stored {
            self.grant_deadlines.end(&grant.id);
            return Err(ServiceError::new(
                ErrorCode::TargetChanged,
                format!(
                    "{} changed after access was asked for. Nothing was granted. Try again.",
                    rt.name()
                ),
            )
            .with_action(NextAction::Retry));
        }
        self.record(Audit {
            kind: AuditKind::Grant,
            actor: &request.actor,
            rt: Some(rt),
            request_id: "-",
            allowed_by,
            elapsed: Duration::ZERO,
            rows: None,
            outcome: Outcome::Granted,
        })
        .await;
        self.publish_grant(&grant).await;
        Ok(grant)
    }
}
