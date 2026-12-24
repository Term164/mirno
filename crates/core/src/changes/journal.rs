//! What is written down about a change that was approved.
//!
//! Before the commit: a receipt that is pending, and the way back. After it: what became of it.
//! Each step is one durable transaction, so the receipt, the way back, the proposal and the
//! receipt of the change it takes back always tell the same story.

use super::{
    Preview,
    states::{Step, after, is_open},
};
use crate::{
    Service,
    runtime::ConnRuntime,
    util::{stamp, store_error},
};
use chrono::Duration as Span;
use mirno_contracts::{
    ErrorCode, Proposal, ProposalId, ProposalState, Receipt, ReceiptId, ReceiptState,
    RecoveryCoverage, ServiceError,
};
use mirno_drivers::ChangeSet;
use mirno_store::{Db, Moved, Recovery, StoreError};
use serde::{Deserialize, Serialize};

/// Everything a revert or a check of the outcome needs. Kept sealed. Its form in the file is
/// pinned by a test below, together with [`mirno_store::CHANGE_FORMAT`].
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct WayBack {
    /// The fingerprint of the database that was changed.
    database: String,
    /// The change as it was applied.
    pub set: ChangeSet,
}

impl WayBack {
    /// The same connection can lead to another database after it was set up again.
    pub(super) fn check_database(
        &self,
        fingerprint: &str,
        rt: &ConnRuntime,
    ) -> Result<(), ServiceError> {
        if self.database == fingerprint {
            return Ok(());
        }
        Err(ServiceError::new(
            ErrorCode::IdentityMismatch,
            format!(
                "{} now leads to another database than the one that was changed.",
                rt.name()
            ),
        ))
    }
}

/// What became of a change after its commit was asked for.
pub(super) enum Fate {
    Saved { at: Option<String> },
    NotSaved(ServiceError),
    Unknown,
}

/// The records that changed together.
pub(super) struct Closed {
    pub receipt: Receipt,
    pub proposal: Option<Proposal>,
    /// The receipt of the change that this one took back.
    pub reverted: Option<Receipt>,
}

fn no_way_back(receipt: &mut Receipt, reason: &str) {
    receipt.recovery = RecoveryCoverage::None {
        reason: reason.to_owned(),
    };
    receipt.recovery_expires_at = None;
}

/// Deletes the old and new values. The receipt says why they are gone.
pub(super) fn delete_way_back(
    db: &Db<'_>,
    id: &ReceiptId,
    reason: &str,
) -> Result<Option<Receipt>, StoreError> {
    db.delete_recovery(id)?;
    db.change_receipt(id, |receipt| {
        no_way_back(receipt, reason);
        true
    })
}

/// Writes down the fate of a change. Runs inside a transaction of the caller. `None` when the
/// receipt is not open any more, and then nothing is written.
pub(super) fn close(
    db: &Db<'_>,
    id: &ReceiptId,
    fate: &Fate,
) -> Result<Option<Closed>, StoreError> {
    let mut was_open = false;
    let changed = db.change_receipt(id, |receipt| {
        was_open = is_open(receipt.state);
        if !was_open {
            return false;
        }
        match fate {
            Fate::Saved { at } => {
                receipt.state = ReceiptState::Committed;
                receipt.committed_at.clone_from(at);
                receipt.evidence = None;
            }
            Fate::NotSaved(_) => {
                receipt.state = ReceiptState::NotCommitted;
                receipt.evidence = None;
                no_way_back(receipt, "Nothing was changed.");
            }
            Fate::Unknown => receipt.state = ReceiptState::Unknown,
        }
        true
    })?;
    let Some(receipt) = changed.filter(|_| was_open) else {
        return Ok(None);
    };
    if matches!(fate, Fate::NotSaved(_)) {
        db.delete_recovery(id)?;
    }
    let next = match fate {
        Fate::Saved { .. } => ProposalState::Committed {
            receipt_id: id.clone(),
        },
        Fate::NotSaved(error) => ProposalState::Failed {
            error: error.clone(),
        },
        Fate::Unknown => ProposalState::OutcomeUnknown {
            receipt_id: id.clone(),
        },
    };
    let moved = db.move_proposal_within(&receipt.proposal_id, |state| {
        after(state, Step::Close, || next)
    })?;
    let proposal = match moved {
        Some(Moved::Done(proposal)) => Some(proposal),
        _ => None,
    };
    let reverted = match (&receipt.reverts, fate) {
        (Some(original), Fate::Saved { .. }) => {
            db.delete_recovery(original)?;
            db.change_receipt(original, |original| {
                original.reverted_by = Some(id.clone());
                no_way_back(original, "This change was reverted.");
                true
            })?
        }
        _ => None,
    };
    Ok(Some(Closed {
        receipt,
        proposal,
        reverted,
    }))
}

impl Service {
    /// Keeps the pending receipt and the way back of the change that was `made`, on the disk itself.
    /// It has the keys that the database gave to rows that were added. Nothing may be committed
    /// before this returned.
    pub(super) async fn journal(
        &self,
        proposal: &Proposal,
        preview: &Preview,
        made: ChangeSet,
    ) -> Result<ReceiptId, ServiceError> {
        let days = self.changes.limits.retention_days;
        let expires_at = stamp(self.clock.now() + Span::days(i64::from(days)));
        let receipt = Receipt {
            id: ReceiptId::generate(),
            proposal_id: proposal.id.clone(),
            target: proposal.target.clone(),
            title: proposal.title.clone(),
            action: made.action,
            rows: u32::try_from(made.rows.len()).unwrap_or(u32::MAX),
            state: ReceiptState::Pending,
            committed_at: None,
            recovery: RecoveryCoverage::Revert {
                retention_days: days,
            },
            recovery_expires_at: Some(expires_at.clone()),
            reverts: proposal.reverts.clone(),
            reverted_by: None,
            evidence: None,
        };
        let recovery = Recovery {
            expires_at,
            content: WayBack {
                database: preview.identity.fingerprint.clone(),
                set: made,
            },
        };
        let id = receipt.id.clone();
        self.db(move |db| {
            db.durable_transaction(|db| {
                db.insert_receipt(&receipt)?;
                db.insert_recovery(&receipt.id, &recovery)
            })
        })
        .await?;
        Ok(id)
    }

    /// Writes down what became of a change and tells the windows.
    pub(super) async fn close_receipt(
        &self,
        id: &ReceiptId,
        fate: Fate,
    ) -> Result<Option<Closed>, ServiceError> {
        let key = id.clone();
        let closed = self
            .store
            .call_patiently(self.record_patience(), move |db| {
                db.durable_transaction(|db| close(db, &key, &fate))
            })
            .await
            .map_err(store_error)?;
        if let Some(closed) = &closed {
            self.publish_receipt(&closed.receipt).await;
            if let Some(reverted) = &closed.reverted {
                self.publish_receipt(reverted).await;
            }
            if let Some(proposal) = &closed.proposal {
                self.publish_proposal(proposal).await;
            }
        }
        Ok(closed)
    }

    /// Ends a proposal that was being applied and never got as far as a commit.
    pub(super) async fn end_unapplied(
        &self,
        id: &ProposalId,
        next: ProposalState,
    ) -> Result<(), ServiceError> {
        let key = id.clone();
        let moved = self
            .store
            .call_patiently(self.record_patience(), move |db| {
                db.move_proposal(&key, |state| {
                    after(state, Step::EndUnapplied, || next.clone())
                })
            })
            .await
            .map_err(store_error)?;
        if let Some(Moved::Done(proposal)) = moved {
            self.publish_proposal(&proposal).await;
        }
        Ok(())
    }

    /// The old and new values of a change, while they are kept.
    pub(super) async fn way_back(&self, id: &ReceiptId) -> Result<Option<WayBack>, ServiceError> {
        let key = id.clone();
        let recovery = self.db(move |db| db.get_recovery::<WayBack>(&key)).await?;
        let now = stamp(self.clock.now());
        Ok(recovery
            .filter(|recovery| recovery.expires_at > now)
            .map(|recovery| recovery.content))
    }

    pub(super) async fn receipt(&self, id: &ReceiptId) -> Result<Receipt, ServiceError> {
        let key = id.clone();
        self.db(move |db| db.get_receipt(&key))
            .await?
            .ok_or_else(|| crate::util::not_found("receipt"))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "tests")]
    use super::WayBack;

    /// As files of people hold it. When this fails, those files cannot be read any more: give the
    /// new form the next number in `mirno-store` instead of editing the text.
    #[test]
    fn a_way_back_from_an_earlier_version_can_be_read() {
        assert_eq!(mirno_store::CHANGE_FORMAT, 1);
        let typed: Vec<String> = [
            "bool",
            "int",
            "decimal",
            "float",
            "text",
            "json",
            "date",
            "time",
            "timestamp",
            "uuid",
            "bytes",
            "unknown",
        ]
        .map(|kind| format!(r#"{{"t":"typed","v":{{"kind":"{kind}","text":"x"}}}}"#))
        .into();
        let kept = [
            r#"{"database":"f","set":{"table":{"schema":"main","name":"people"},"#,
            r#""keyColumns":["id"],"changedColumns":["a","b"],"rows":[{"#,
            r#""key":[{"t":"integer","v":7}],"#,
            r#""before":[{"t":"null"},{"t":"real","v":4609434218613702656}],"#,
            &format!(r#""after":[{{"t":"text","v":"x"}},{}],"#, typed.join(",")),
            r#""digestBefore":"d1","digestAfter":"d2"}],"#,
            r#""sql":"UPDATE people SET a = ? WHERE id = ?","definition":"d3","#,
            r#""comparedColumns":["id","a"]}}"#,
        ]
        .concat();
        let read: WayBack = serde_json::from_str(&kept).unwrap();
        assert_eq!(serde_json::to_string(&read).unwrap(), kept);
        let without = kept.replace(r#","comparedColumns":["id","a"]"#, "");
        let read: WayBack = serde_json::from_str(&without).unwrap();
        assert_eq!(serde_json::to_string(&read).unwrap(), without);
        let marked = kept.replace(
            r#""digestAfter":"d2""#,
            r#""digestAfter":"d2","columnsBefore":["1a","2b"],"columnsAfter":["1a","3c"]"#,
        );
        let read: WayBack = serde_json::from_str(&marked).unwrap();
        assert_eq!(serde_json::to_string(&read).unwrap(), marked);
        // Rows that were added or deleted. An update is kept without either word.
        let deleted = [
            r#"{"database":"f","set":{"action":"delete","table":{"schema":"main","name":"people"},"#,
            r#""keyColumns":["id"],"changedColumns":["a"],"rows":[{"#,
            r#""key":[{"t":"integer","v":7}],"before":[{"t":"null"}],"after":[],"#,
            r#""digestBefore":"d1","digestAfter":"gone"}],"#,
            r#""sql":"DELETE FROM people WHERE id = ?","#,
            r#""inverseSql":"INSERT INTO people (id, a) VALUES (?, ?)","definition":"d3"}}"#,
        ]
        .concat();
        let read: WayBack = serde_json::from_str(&deleted).unwrap();
        assert_eq!(serde_json::to_string(&read).unwrap(), deleted);
        let back = serde_json::to_string(&read.set.inverse()).unwrap();
        assert!(back.starts_with(r#"{"action":"insert""#), "{back}");
        assert!(back.contains(r#""digestBefore":"gone""#), "{back}");
        assert!(
            back.contains(r#""inverseSql":"DELETE FROM people"#),
            "{back}"
        );
    }
}
