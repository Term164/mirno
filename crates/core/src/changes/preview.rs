//! Finding out what a proposal means right now, and fixing it for the review.

use super::{
    Preview,
    states::{Step, after, may},
    words,
};
use crate::{
    Service,
    audit::{Audit, AuditKind, Outcome},
    query::denied_columns,
    runtime::ConnRuntime,
    util::{not_found, plain_name, stamp},
};
use chrono::Duration as Span;
use mirno_contracts::{
    Actor, ChangeAction, ErrorCode, NextAction, PreviewId, Proposal, ProposalId, ProposalState,
    RecoveryCoverage, ServiceError,
};
use mirno_drivers::{
    ChangeRequest, Compared, ReadScope, Resolved, Session, SessionRole, WriteRights,
};
use mirno_policy::ChangeStatement;
use mirno_store::Moved;
use std::{sync::Arc, time::Instant};

pub(super) fn acted_on() -> ServiceError {
    ServiceError::new(
        ErrorCode::Conflict,
        "This proposal has already been acted on and cannot be reviewed again.",
    )
}

fn ineligible(reason: impl Into<String>) -> Found {
    Found::Not(Box::new(ProposalState::Ineligible {
        reason: reason.into(),
    }))
}

/// What looking up a proposal gave.
enum Found {
    Ready(Arc<Preview>),
    /// It cannot be approved, and this state says why.
    Not(Box<ProposalState>),
}

impl Service {
    /// The connection a proposal was written for, as long as it is still the same one.
    pub(super) fn reviewed_runtime(
        &self,
        proposal: &Proposal,
    ) -> Result<Arc<ConnRuntime>, ServiceError> {
        let rt = self.runtime(&proposal.target.connection_id)?;
        if rt.revision() != proposal.target.revision {
            if proposal.test_of.is_some() {
                return Err(ServiceError::new(
                    ErrorCode::TargetChanged,
                    format!(
                        "{} was reconfigured after this test was started. Go back to the change and test it again.",
                        rt.name()
                    ),
                ));
            }
            return Err(ServiceError::new(
                ErrorCode::TargetChanged,
                format!(
                    "{} was reconfigured after this change was written. Copy the change to use it there.",
                    rt.name()
                ),
            )
            .with_action(NextAction::CopyToCurrentRevision));
        }
        Ok(rt)
    }

    /// Reads the rows the proposal would change and keeps them for one approval. An earlier
    /// preview of it ends, whatever comes out. When this look is ended before it is done, for
    /// example because a test on a dump was started, nothing of it is kept.
    pub(super) async fn preview_change(
        self: &Arc<Self>,
        request_id: &str,
        id: &ProposalId,
    ) -> Result<Proposal, ServiceError> {
        let _work = self.begin_work()?;
        let started = Instant::now();
        let proposal = self.proposal(id).await?;
        if !may(&proposal.state, Step::LookUp) {
            return Err(acted_on());
        }
        self.expire(id).await?;
        let rt = self.reviewed_runtime(&proposal)?;
        let look = self.changes.begin_look(id);
        let found = self.look_up(&rt, &proposal).await?;
        let (next, preview) = match found {
            Found::Not(state) => (*state, None),
            Found::Ready(preview) => {
                let state = ProposalState::Previewed {
                    preview_id: preview.id.clone(),
                    plan: words::plan(&preview.set, preview.warnings.clone()),
                    recovery: RecoveryCoverage::Revert {
                        retention_days: self.changes.limits.retention_days,
                    },
                    server: preview.identity.server_version.clone(),
                    previewed_at: stamp(self.clock.now()),
                    expires_at: stamp(preview.expires_at),
                };
                (state, Some(preview))
            }
        };
        let (service, key, current) = (Arc::clone(self), id.clone(), look.clone());
        let moved = self
            .db(move |db| {
                db.move_proposal(&key, |state| {
                    let wanted =
                        may(state, Step::LookUp) && service.changes.is_looking(&key, &current);
                    wanted.then_some(next)
                })
            })
            .await?
            .ok_or_else(|| not_found("proposal"))?;
        let proposal = match moved {
            Moved::Done(proposal) => proposal,
            Moved::Refused(proposal) if may(&proposal.state, Step::LookUp) => return Ok(proposal),
            Moved::Refused(_) => return Err(acted_on()),
        };
        let rows = preview.as_ref().map(|p| p.set.rows.len());
        if let Some(preview) = preview
            && !self.changes.keep_preview(id, &look, preview)
        {
            // Ended after the state was stored, so the state follows.
            self.expire(id).await?;
            return self.proposal(id).await;
        }
        self.record(Audit {
            kind: AuditKind::Change,
            actor: &Actor::Person,
            rt: Some(&rt),
            request_id,
            authorization: &format!("person:{id}"),
            elapsed: started.elapsed(),
            rows: rows.and_then(|n| u32::try_from(n).ok()),
            outcome: Outcome::Previewed,
        })
        .await;
        self.publish_proposal(&proposal).await;
        Ok(proposal)
    }

    /// Ends the preview of a proposal. It has to be looked up again before an approval.
    pub(super) async fn expire(&self, id: &ProposalId) -> Result<(), ServiceError> {
        self.changes.end_preview(id);
        let key = id.clone();
        let moved = self
            .db(move |db| {
                db.move_proposal(&key, |state| {
                    after(state, Step::Expire, || ProposalState::Expired)
                })
            })
            .await?;
        if let Some(Moved::Done(proposal)) = moved {
            self.publish_proposal(&proposal).await;
        }
        Ok(())
    }

    async fn look_up(
        self: &Arc<Self>,
        rt: &Arc<ConnRuntime>,
        proposal: &Proposal,
    ) -> Result<Found, ServiceError> {
        if let Some(reason) = self.changes_off() {
            return Ok(ineligible(reason));
        }
        // A session of its own, so that none of what it learns is left in one that is reused.
        let _place = rt.place(SessionRole::Console).await?;
        let mut session = self.open_db_session(rt, SessionRole::Console).await?;
        let capabilities = self.with_changes(rt, session.capabilities());
        if let Some(reason) = capabilities.transactional_writes.reason() {
            return Ok(ineligible(reason));
        }
        if let Some(test) = &proposal.test_of
            && let Some(reason) = self.same_database(test, rt, session.identity()).await?
        {
            return Ok(ineligible(reason));
        }
        match &proposal.reverts {
            Some(receipt) => {
                self.look_up_revert(rt, proposal, receipt, session.as_mut())
                    .await
            }
            None => self.look_up_draft(rt, proposal, session.as_mut()).await,
        }
    }

    fn preview_of(
        &self,
        rt: &Arc<ConnRuntime>,
        proposal: &Proposal,
        session: &dyn Session,
        set: mirno_drivers::ChangeSet,
        warnings: Vec<String>,
    ) -> Arc<Preview> {
        let lasts = Span::seconds(i64::from(self.changes.limits.preview_seconds));
        Arc::new(Preview {
            id: PreviewId::generate(),
            rt: Arc::clone(rt),
            identity: session.identity().clone(),
            set,
            warnings,
            reverts: proposal.reverts.clone(),
            expires_at: self.clock.now() + lasts,
        })
    }

    async fn look_up_draft(
        self: &Arc<Self>,
        rt: &Arc<ConnRuntime>,
        proposal: &Proposal,
        session: &mut dyn Session,
    ) -> Result<Found, ServiceError> {
        let statement = match mirno_policy::read_change(rt.seed.dialect, &proposal.proposed_sql) {
            Ok(statement) => statement,
            // The text cannot change any more, so this is what stays true of the proposal.
            Err(error) => return Ok(ineligible(error.message)),
        };
        if statement.action() != ChangeAction::Update
            && let Some(reason) = rows_stay(rt, &statement.table.name)
        {
            return Ok(ineligible(reason));
        }
        let columns = statement.columns();
        let restricted = columns
            .iter()
            .find(|column| rt.restricted.contains(&statement.table.name, column));
        if let Some(column) = restricted {
            return Ok(ineligible(format!(
                "{column} is a restricted column. Mirno does not change it."
            )));
        }
        let limits = &self.changes.limits;
        let request = ChangeRequest {
            scope: self.change_scope(rt).await?,
            rows_max: limits.rows_max,
            value_max_bytes: limits.value_max_bytes,
            timeout: self.changes.read_timeout(),
            statement: statement.clone(),
        };
        Ok(match session.resolve_change(request).await {
            Ok(Resolved::Ready {
                set,
                unchanged,
                notes,
            }) => {
                let warnings = [warnings(&statement, unchanged), notes].concat();
                Found::Ready(self.preview_of(rt, proposal, session, *set, warnings))
            }
            Ok(Resolved::Refused { reason }) => ineligible(reason),
            // Nothing outside can change these two, so they are properties of the text.
            Err(error)
                if matches!(
                    error.code,
                    ErrorCode::DatabaseError | ErrorCode::PermissionDenied
                ) =>
            {
                ineligible(error.message)
            }
            Err(error) => return Err(error.into()),
        })
    }

    /// What the conditions and new values may read. A person may see restricted columns, but the
    /// text can come from an agent, which would learn from the outcome.
    ///
    /// # Errors
    /// Fails when columns are restricted and the table definitions cannot be read. They say in
    /// which schemas a restricted table is.
    async fn change_scope(
        self: &Arc<Self>,
        rt: &Arc<ConnRuntime>,
    ) -> Result<ReadScope, ServiceError> {
        let known = if rt.restricted.is_empty() {
            Vec::new()
        } else {
            self.catalog(rt, false).await?.tables
        };
        Ok(ReadScope {
            tables: None,
            denied_columns: denied_columns(&rt.default_schema(), &known, &rt.restricted, &[]),
        })
    }

    /// The rows of a revert are known. It is only checked that nobody changed them since.
    async fn look_up_revert(
        &self,
        rt: &Arc<ConnRuntime>,
        proposal: &Proposal,
        receipt: &mirno_contracts::ReceiptId,
        session: &mut dyn Session,
    ) -> Result<Found, ServiceError> {
        let Some(way_back) = self.way_back(receipt).await? else {
            return Ok(ineligible(
                "The old values are not kept any more, so Mirno cannot revert this change.",
            ));
        };
        way_back.check_database(&session.identity().fingerprint, rt)?;
        let set = way_back.set.inverse();
        if set.action != ChangeAction::Update
            && let Some(reason) = rows_stay(rt, &set.table.name)
        {
            return Ok(ineligible(reason));
        }
        let limits = &self.changes.limits;
        let compared = session
            .compare_change(
                set.clone(),
                limits.value_max_bytes,
                self.changes.read_timeout(),
            )
            .await?;
        Ok(match compared {
            Compared::TableChanged => ineligible(format!(
                "The table {} was altered after this change, so its old rows do not fit any more.",
                set.table.name
            )),
            Compared::Rows(rows) => match words::differences(&set, rows, true) {
                Some(found) => Found::Not(Box::new(ProposalState::Conflict {
                    summary: found.summary,
                    rows: found.rows,
                })),
                None => Found::Ready(self.preview_of(rt, proposal, session, set, Vec::new())),
            },
        })
    }
}

/// Why no row of a table is added or deleted on this connection, if so.
pub(super) fn rows_stay(rt: &ConnRuntime, table: &str) -> Option<String> {
    if rt.write_rights() != WriteRights::EveryRow {
        return Some(
            "Mirno adds and deletes rows only on Local connections. Elsewhere it updates them. This change can be copied and run elsewhere."
                .to_owned(),
        );
    }
    // The way back would have to keep its value, and the review would have to show it.
    rt.restricted.has_table(table).then(|| {
        format!(
            "{} has a restricted column, so Mirno does not add or delete its rows.",
            plain_name(table)
        )
    })
}

fn warnings(statement: &ChangeStatement, unchanged: u32) -> Vec<String> {
    let mut warnings = Vec::new();
    if statement.is_for_every_row() {
        warnings
            .push("The change has no condition, so it is for every row of the table.".to_owned());
    }
    match unchanged {
        0 => {}
        1 => warnings.push("1 more row matches and has the new values already.".to_owned()),
        many => warnings.push(format!(
            "{many} more rows match and have the new values already."
        )),
    }
    warnings
}
