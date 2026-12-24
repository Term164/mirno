//! What the last run left open. Decided before a window can see any of it.

use super::{
    journal::{Fate, close},
    states::{Step, after},
};
use crate::{Service, util::store_error};
use mirno_contracts::{ErrorCode, ProposalState, ReceiptState, ServiceError};
use mirno_store::{Db, StoreError};

fn stopped_before() -> ServiceError {
    ServiceError::new(
        ErrorCode::Cancelled,
        "Mirno stopped before this change was saved. Nothing was changed.",
    )
}

/// A receipt is written before the commit is asked for, so one that is still pending says that
/// the answer never came. A change without one never got that far.
fn close_last_run(db: &Db<'_>) -> Result<(), StoreError> {
    let proposals = db.all_proposals()?;
    for receipt in db.all_receipts()? {
        if receipt.state != ReceiptState::Pending {
            continue;
        }
        let proposal = proposals.iter().find(|p| p.id == receipt.proposal_id);
        // The proposal was ended because keeping the receipt seemed to fail. The writer was
        // dropped then.
        let ended =
            proposal.is_some_and(|proposal| matches!(proposal.state, ProposalState::Failed { .. }));
        let fate = if ended {
            Fate::NotSaved(stopped_before())
        } else {
            Fate::Unknown
        };
        close(db, &receipt.id, &fate)?;
    }
    for proposal in proposals {
        db.move_proposal_within(&proposal.id, |state| {
            after(state, Step::Expire, || ProposalState::Expired).or_else(|| {
                after(state, Step::EndUnapplied, || ProposalState::Failed {
                    error: stopped_before(),
                })
            })
        })?;
    }
    Ok(())
}

impl Service {
    pub(crate) async fn close_changes_of_last_run(&self) -> Result<(), ServiceError> {
        self.store
            .call(|db| db.durable_transaction(close_last_run))
            .await
            .map_err(store_error)?;
        self.sweep_changes().await
    }
}
