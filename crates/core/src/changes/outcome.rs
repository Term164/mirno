//! A receipt whose commit was not answered. Reading the rows gives evidence, and a person decides.

use super::journal::Fate;
use crate::{
    Service, SettlePrompt,
    audit::{Audit, AuditKind, Outcome},
    util::{not_found, stamp},
};
use mirno_contracts::{
    Actor, ErrorCode, OutcomeEvidence, Receipt, ReceiptId, ReceiptState, ServiceError,
};
use mirno_drivers::{Compared, RowState, SessionRole};
use std::time::Duration;

fn already_known() -> ServiceError {
    ServiceError::new(
        ErrorCode::Conflict,
        "The outcome of this change is known already.",
    )
}

impl Service {
    async fn unknown_receipt(&self, id: &ReceiptId) -> Result<Receipt, ServiceError> {
        let receipt = self.receipt(id).await?;
        if receipt.state != ReceiptState::Unknown {
            return Err(already_known());
        }
        self.changes.require_ended(id)?;
        Ok(receipt)
    }

    /// Counts how many rows hold the new values and how many the old. The receipt stays unknown:
    /// someone else could have written the same values.
    pub(crate) async fn check_outcome(&self, id: &ReceiptId) -> Result<Receipt, ServiceError> {
        let _work = self.begin_work()?;
        let receipt = self.unknown_receipt(id).await?;
        let Some(way_back) = self.way_back(id).await? else {
            return Err(ServiceError::new(
                ErrorCode::ResultExpired,
                "The old and new values are not kept any more, so Mirno cannot compare the rows.",
            ));
        };
        let rt = self.runtime(&receipt.target.connection_id)?;
        let _place = rt.place(SessionRole::Console).await?;
        // Until then a file can refuse every read.
        self.connector
            .finish_interrupted_write(&rt.seed.endpoint)
            .await?;
        let mut session = self.open_db_session(&rt, SessionRole::Console).await?;
        way_back.check_database(&session.identity().fingerprint, &rt)?;
        let compared = session
            .compare_change(
                way_back.set,
                self.changes.limits.value_max_bytes,
                self.changes.read_timeout(),
            )
            .await?;
        let Compared::Rows(rows) = compared else {
            return Err(ServiceError::new(
                ErrorCode::Conflict,
                "The table was altered after this change, so Mirno cannot compare the rows.",
            ));
        };
        let count = |state| {
            let found = rows.iter().filter(|row| row.state == state).count();
            u32::try_from(found).unwrap_or(u32::MAX)
        };
        let evidence = OutcomeEvidence {
            checked_at: stamp(self.clock.now()),
            new_values: count(RowState::After),
            old_values: count(RowState::Before),
            other: count(RowState::Other),
        };
        let key = id.clone();
        let receipt = self
            .db(move |db| {
                db.transaction(|db| {
                    db.change_receipt(&key, |receipt| {
                        let open = receipt.state == ReceiptState::Unknown;
                        if open {
                            receipt.evidence = Some(evidence);
                        }
                        open
                    })
                })
            })
            .await?
            .ok_or_else(|| not_found("receipt"))?;
        self.publish_receipt(&receipt).await;
        Ok(receipt)
    }

    /// A person says what the outcome was. The native dialog decides, not the request.
    pub(crate) async fn settle_outcome(
        &self,
        request_id: &str,
        id: &ReceiptId,
        saved: bool,
    ) -> Result<Receipt, ServiceError> {
        let _asking = self.changes.begin_asking()?;
        let receipt = self.unknown_receipt(id).await?;
        let place = self.place_of(&receipt.target).await?;
        let prompt = SettlePrompt {
            project_name: place.project_name,
            connection_name: place.connection_name,
            environment: place.environment,
            title: receipt.title.clone(),
            action: receipt.action,
            rows: receipt.rows,
            saved,
            evidence: receipt.evidence.clone(),
        };
        if !self
            .confirm(self.confirmation.confirm_settlement(prompt))
            .await
        {
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "This was not confirmed. The outcome stays unknown.",
            ));
        }
        let (fate, outcome) = if saved {
            // Nobody knows when.
            (Fate::Saved { at: None }, Outcome::SettledSaved)
        } else {
            let error = ServiceError::new(
                ErrorCode::OutcomeUnknown,
                "The answer to the commit was lost. A person checked and marked the change as not saved.",
            );
            (Fate::NotSaved(error), Outcome::SettledNotSaved)
        };
        let closed = self
            .close_receipt(id, fate)
            .await?
            .ok_or_else(already_known)?;
        self.record_receipt(request_id, &closed.receipt, outcome)
            .await;
        Ok(closed.receipt)
    }

    /// One line of the audit trail for what a person did with a receipt.
    pub(super) async fn record_receipt(
        &self,
        request_id: &str,
        receipt: &Receipt,
        outcome: Outcome,
    ) {
        let rt = self.connections.get(&receipt.target.connection_id);
        self.record(Audit {
            kind: AuditKind::Change,
            actor: &Actor::Person,
            rt: rt.as_deref(),
            request_id,
            authorization: &format!("person:{}", receipt.id),
            elapsed: Duration::ZERO,
            rows: Some(receipt.rows),
            outcome,
        })
        .await;
    }
}
