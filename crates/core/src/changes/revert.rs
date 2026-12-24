//! The way back from a change, while it is kept.

use super::{
    journal::delete_way_back,
    states::{Step, may},
};
use crate::{
    ForgetPrompt, Service,
    audit::Outcome,
    util::{not_found, stamp, store_error},
};
use mirno_contracts::{
    Actor, ChangeAction, Environment, ErrorCode, Proposal, ProposalId, ProposalState, Receipt,
    ReceiptId, ReceiptState, RecoveryCoverage, ServiceError, Target,
};
use std::{sync::Arc, time::Duration};

/// Where a change was made, by the names people know.
pub(super) struct Place {
    pub project_name: String,
    pub connection_name: String,
    pub environment: Environment,
}

fn refused(message: impl Into<String>) -> ServiceError {
    ServiceError::new(ErrorCode::Conflict, message)
}

impl Service {
    /// The names come from the store, so a change of a removed connection still has them.
    pub(super) async fn place_of(&self, target: &Target) -> Result<Place, ServiceError> {
        let project = self.project(&target.project_id).await?;
        if let Some(rt) = self.connections.get(&target.connection_id) {
            return Ok(Place {
                project_name: project.name,
                connection_name: rt.name(),
                environment: rt.seed.environment,
            });
        }
        let id = target.connection_id.clone();
        let record = self
            .db(move |db| db.get_connection(&id))
            .await?
            .ok_or_else(|| not_found("connection"))?;
        Ok(Place {
            project_name: project.name,
            connection_name: record.name,
            environment: record.environment,
        })
    }

    /// The proposal a person can go on with instead of a new one, on the connection as it is now.
    pub(super) async fn open_proposal(
        &self,
        target: &Target,
        is_same: impl Fn(&Proposal) -> bool + Send + 'static,
    ) -> Result<Option<Proposal>, ServiceError> {
        let target = target.clone();
        self.db(move |db| {
            let proposals = db.list_proposals(&target.project_id)?;
            Ok(proposals.into_iter().find(|proposal| {
                proposal.target.connection_id == target.connection_id
                    && proposal.target.revision == target.revision
                    && may(&proposal.state, Step::GoOn)
                    && is_same(proposal)
            }))
        })
        .await
    }

    /// Drafts the way back. It is reviewed and approved like any other change. When one is open
    /// already, that one is the answer.
    pub(crate) async fn revert_receipt(&self, id: &ReceiptId) -> Result<Proposal, ServiceError> {
        let receipt = self.receipt(id).await?;
        if receipt.state != ReceiptState::Committed {
            return Err(refused("Only a change that was saved can be reverted."));
        }
        if let RecoveryCoverage::None { reason } = &receipt.recovery {
            return Err(refused(reason.clone()));
        }
        let Some(way_back) = self.way_back(id).await? else {
            return Err(refused("The time to revert this change is over."));
        };
        let rt = self.runtime(&receipt.target.connection_id)?;
        let target = rt.target();
        let wanted = id.clone();
        let is_same = move |proposal: &Proposal| proposal.reverts.as_ref() == Some(&wanted);
        if let Some(open) = self.open_proposal(&target, is_same).await? {
            return Ok(open);
        }
        let set = way_back.set.inverse();
        let proposal = Proposal {
            id: ProposalId::generate(),
            thread_id: None,
            actor: Actor::Person,
            target,
            title: format!("Revert: {}", receipt.title),
            intent: match set.action {
                ChangeAction::Update => format!(
                    "Put back the old values of \u{201C}{}\u{201D}.",
                    receipt.title
                ),
                ChangeAction::Delete => {
                    format!("Delete what \u{201C}{}\u{201D} added.", receipt.title)
                }
                ChangeAction::Insert => {
                    format!("Put back what \u{201C}{}\u{201D} deleted.", receipt.title)
                }
            },
            proposed_sql: set.sql,
            reverts: Some(id.clone()),
            test_of: None,
            state: ProposalState::Draft,
            created_at: stamp(self.clock.now()),
        };
        self.add_proposal(&proposal, None).await?;
        Ok(proposal)
    }

    /// Deletes the old and new values now. The native dialog decides, not the request.
    pub(crate) async fn forget_recovery(
        &self,
        request_id: &str,
        id: &ReceiptId,
    ) -> Result<Receipt, ServiceError> {
        let _asking = self.changes.begin_asking()?;
        let receipt = self.receipt(id).await?;
        if receipt.state == ReceiptState::Pending {
            return Err(refused(
                "This change is being applied. Wait until it is done.",
            ));
        }
        self.changes.require_ended(id)?;
        if let RecoveryCoverage::None { reason } = &receipt.recovery {
            return Err(refused(reason.clone()));
        }
        let place = self.place_of(&receipt.target).await?;
        let prompt = ForgetPrompt {
            project_name: place.project_name,
            connection_name: place.connection_name,
            environment: place.environment,
            title: receipt.title.clone(),
            rows: receipt.rows,
            outcome_unknown: receipt.state == ReceiptState::Unknown,
        };
        if !self
            .confirm(self.confirmation.confirm_forgetting(prompt))
            .await
        {
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "This was not confirmed. Nothing was deleted.",
            ));
        }
        let receipt = self
            .delete_ways_back(vec![id.clone()], "A person deleted the old values.")
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| not_found("receipt"))?;
        self.record_receipt(request_id, &receipt, Outcome::WayBackDeleted)
            .await;
        Ok(receipt)
    }

    async fn delete_ways_back(
        &self,
        ids: Vec<ReceiptId>,
        reason: &'static str,
    ) -> Result<Vec<Receipt>, ServiceError> {
        for proposal in ids.iter().flat_map(|id| self.changes.end_reverts_of(id)) {
            self.expire(&proposal).await?;
        }
        let receipts = self
            .store
            .call(move |db| {
                db.transaction(|db| {
                    ids.iter()
                        .filter_map(|id| delete_way_back(db, id, reason).transpose())
                        .collect::<Result<Vec<_>, _>>()
                })
            })
            .await
            .map_err(store_error)?;
        for receipt in &receipts {
            self.publish_receipt(receipt).await;
        }
        Ok(receipts)
    }

    /// Deletes every way back that is over its time, and the previews that nobody approved.
    pub(super) async fn sweep_changes(&self) -> Result<(), ServiceError> {
        let now = self.clock.now();
        for proposal in self.changes.end_where(|preview| preview.expires_at <= now) {
            self.expire(&proposal).await?;
        }
        let at = stamp(now);
        let over = self.db(move |db| db.expired_recoveries(&at)).await?;
        if !over.is_empty() {
            self.delete_ways_back(over, "The time to revert this change is over.")
                .await?;
        }
        Ok(())
    }

    /// Ends with the service.
    pub(crate) fn watch_ways_back(self: &Arc<Self>) {
        let service = Arc::downgrade(self);
        let pause = Duration::from_millis(self.changes.limits.sweep_ms);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(pause).await;
                let Some(service) = service.upgrade() else {
                    return;
                };
                if let Err(error) = service.sweep_changes().await {
                    tracing::warn!(code = ?error.code, "ways back over their time could not be deleted");
                }
            }
        });
    }
}
