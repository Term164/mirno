//! Writing an approved change: the way back first, then the commit.

use super::{Preview, journal::Fate, words};
use crate::{
    Service,
    audit::{AllowedBy, Audit, AuditKind, Outcome},
    runtime::ConnRuntime,
    util::{Guard, stamp},
};
use mirno_contracts::{
    Actor, Environment, ErrorCode, NextAction, Proposal, ProposalState, ReceiptId, ServiceError,
};
use mirno_drivers::{ChangeSet, ChangeWriter, CommitOutcome, NotApplied, WriteLimits, WriteRights};
use mirno_policy::EnvironmentRules;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Why an approved change did not get as far as its commit. Nothing of it is in the database.
fn not_applied(preview: &Preview, why: NotApplied) -> ProposalState {
    let conflict = |message: String| ProposalState::Failed {
        error: ServiceError::new(ErrorCode::Conflict, message)
            .with_action(NextAction::RefreshPreview),
    };
    let nothing = words::nothing_done(preview.set.action);
    match why {
        NotApplied::Conflict(rows) => {
            match words::differences(&preview.set, rows, preview.reverts.is_some()) {
                Some(found) => ProposalState::Conflict {
                    summary: found.summary,
                    rows: found.rows,
                },
                None => conflict(format!("The rows changed since the review. {nothing}")),
            }
        }
        NotApplied::TableChanged => conflict(format!(
            "The table {} was altered since the review. {nothing}",
            preview.set.table.name
        )),
        NotApplied::Failed(error) => ProposalState::Failed {
            error: error.into(),
        },
    }
}

pub(crate) fn write_rights(environment: Environment) -> WriteRights {
    if EnvironmentRules::of(environment).adds_and_deletes_rows {
        WriteRights::EveryRow
    } else {
        WriteRights::UpdateRows
    }
}

/// A writer that wrote everything and has not committed, with the change as it was made.
struct Written {
    writer: Box<dyn ChangeWriter>,
    set: ChangeSet,
}

impl ConnRuntime {
    /// What a change may do here. The account for changes may do no more than that either.
    pub(crate) fn write_rights(&self) -> WriteRights {
        write_rights(self.seed.environment)
    }

    /// A change is for the connection as it was reviewed, and only while the person uses it.
    fn accepts_writes(&self) -> Result<(), ServiceError> {
        if self.is_retired() {
            return Err(self.retired_error());
        }
        if self.state.guard().manually_disconnected {
            return Err(ServiceError::new(
                ErrorCode::Disconnected,
                format!("{} is disconnected.", self.name()),
            )
            .with_action(NextAction::Reconnect));
        }
        Ok(())
    }
}

impl Service {
    fn write_limits(&self) -> WriteLimits {
        let limits = &self.changes.limits;
        WriteLimits {
            lock: Duration::from_millis(limits.lock_timeout_ms),
            write: Duration::from_millis(limits.write_timeout_ms),
            commit: Duration::from_millis(limits.commit_timeout_ms),
            value_max_bytes: limits.value_max_bytes,
        }
    }

    /// Applies an approved change once. How it ended is in the proposal and the receipt. An error
    /// means that Mirno could not write that down.
    pub(super) async fn apply_change(
        self: &Arc<Self>,
        request_id: &str,
        proposal: &Proposal,
        preview: &Preview,
    ) -> Result<(), ServiceError> {
        let started = Instant::now();
        let (outcome, written_down) = match self.write_rows(preview).await {
            Ok(written) => self.commit(request_id, proposal, preview, written).await,
            Err(state) => {
                let outcome = Outcome::NotCommitted(match &state {
                    ProposalState::Failed { error } => error.code,
                    _ => ErrorCode::Conflict,
                });
                (outcome, self.end_unapplied(&proposal.id, state).await)
            }
        };
        self.record(Audit {
            kind: AuditKind::Change,
            actor: &Actor::Person,
            rt: Some(&preview.rt),
            request_id,
            allowed_by: AllowedBy::PersonFor(preview.id.to_string()),
            elapsed: started.elapsed(),
            rows: u32::try_from(preview.set.rows.len()).ok(),
            outcome,
        })
        .await;
        written_down
    }

    /// Opens the writer and lets it write everything. The transaction is open afterwards.
    async fn write_rows(&self, preview: &Preview) -> Result<Written, ProposalState> {
        let failed = |error| ProposalState::Failed { error };
        let rt = &preview.rt;
        rt.accepts_writes().map_err(failed)?;
        let (endpoint, credentials) = rt.change_access().map_err(|reason| {
            failed(
                ServiceError::new(ErrorCode::CapabilityDisabled, reason)
                    .with_action(NextAction::OpenConnectionSettings),
            )
        })?;
        let opened = self
            .connector
            .open_writer(
                &endpoint,
                &credentials,
                &preview.identity,
                rt.write_rights(),
                preview.set.clone(),
                self.write_limits(),
            )
            .await;
        let mut writer = opened.map_err(|error| failed(error.into()))?;
        let set = writer
            .apply()
            .await
            .map_err(|why| not_applied(preview, why))?;
        Ok(Written { writer, set })
    }

    /// The last step. Dropping the writer before `commit` is called undoes everything. Says what
    /// happened, and whether that could be written down.
    async fn commit(
        self: &Arc<Self>,
        request_id: &str,
        proposal: &Proposal,
        preview: &Preview,
        Written { mut writer, set }: Written,
    ) -> (Outcome, Result<(), ServiceError>) {
        let kept = match preview.rt.accepts_writes() {
            Ok(()) => self.journal(proposal, preview, set).await.map_err(|_| {
                ServiceError::new(
                    ErrorCode::SecureStorageUnavailable,
                    "Mirno could not keep the way back, so it did not make the change.",
                )
            }),
            Err(error) => Err(error),
        };
        let receipt = match kept {
            Ok(receipt) => receipt,
            Err(error) => {
                drop(writer);
                let outcome = Outcome::NotCommitted(error.code);
                let state = ProposalState::Failed { error };
                return (outcome, self.end_unapplied(&proposal.id, state).await);
            }
        };
        let answer = writer.commit().await;
        let running = answer == CommitOutcome::Unanswered;
        let (fate, outcome) = self.fate(answer);
        if running {
            // Before the receipt is shown, so that nobody can settle it yet.
            self.changes.running.guard().insert(receipt.clone());
        }
        let was_saved = matches!(fate, Fate::Saved { .. });
        let closed = self.close_receipt(&receipt, fate).await;
        if running {
            let (service, request_id) = (Arc::clone(self), request_id.to_owned());
            tokio::spawn(async move {
                service.await_answer(&request_id, &receipt, writer).await;
            });
        }
        let name = preview.rt.name();
        let written_down = closed.map(|_| ()).map_err(|error| {
            tracing::error!(code = ?error.code, "the outcome of a change could not be stored");
            ServiceError::new(
                ErrorCode::OutcomeUnknown,
                if was_saved {
                    format!("The change was saved in {name}, but Mirno could not write that down. After a restart its outcome shows as unknown.")
                } else {
                    format!("Mirno could not write down what became of the change in {name}. After a restart its outcome shows as unknown.")
                },
            )
        });
        (outcome, written_down)
    }

    fn fate(&self, answer: CommitOutcome) -> (Fate, Outcome) {
        match answer {
            CommitOutcome::Committed => (
                Fate::Saved {
                    at: Some(stamp(self.clock.now())),
                },
                Outcome::Committed,
            ),
            CommitOutcome::NotCommitted(error) => {
                let code = error.code;
                (Fate::NotSaved(error.into()), Outcome::NotCommitted(code))
            }
            CommitOutcome::Unknown | CommitOutcome::Unanswered => {
                (Fate::Unknown, Outcome::Unanswered)
            }
        }
    }

    /// A late answer is still the truth, so it settles the receipt. Without one a person does.
    async fn await_answer(
        &self,
        request_id: &str,
        receipt: &ReceiptId,
        writer: Box<dyn ChangeWriter>,
    ) {
        let (fate, outcome) = self.fate(writer.last_answer().await);
        if !matches!(fate, Fate::Unknown) {
            match self.close_receipt(receipt, fate).await {
                Ok(Some(closed)) => {
                    self.record_receipt(request_id, &closed.receipt, outcome)
                        .await;
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::error!(code = ?error.code, "a late outcome could not be stored");
                }
            }
        }
        self.changes.running.guard().remove(receipt);
    }
}
