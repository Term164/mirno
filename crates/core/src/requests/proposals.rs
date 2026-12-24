use crate::{
    Service,
    changes::{Step, after},
    util::{invalid, not_found, stamp},
};
use mirno_contracts::{ConnectionId, ErrorCode, Proposal, ProposalId, ProposalState, ServiceError};
use mirno_store::Moved;

impl Service {
    pub(crate) async fn proposal(&self, id: &ProposalId) -> Result<Proposal, ServiceError> {
        let id = id.clone();
        self.db(move |db| db.get_proposal(&id))
            .await?
            .ok_or_else(|| not_found("proposal"))
    }

    pub(crate) async fn discard_proposal(&self, id: &ProposalId) -> Result<Proposal, ServiceError> {
        let wanted = id.clone();
        match self
            .db(move |db| {
                db.move_proposal(&wanted, |state| {
                    after(state, Step::Discard, || ProposalState::Discarded)
                })
            })
            .await?
            .ok_or_else(|| not_found("proposal"))?
        {
            Moved::Done(proposal) => {
                self.changes.end_preview(id);
                self.publish_proposal(&proposal).await;
                Ok(proposal)
            }
            Moved::Refused(_) => Err(ServiceError::new(
                ErrorCode::Conflict,
                "This proposal has already been acted on and cannot be discarded.",
            )),
        }
    }

    pub(super) async fn copy_proposal(
        &self,
        id: &ProposalId,
        connection: &ConnectionId,
    ) -> Result<Proposal, ServiceError> {
        let source = self.proposal(id).await?;
        if source.reverts.is_some() {
            return Err(invalid(
                "A revert is only for the database that was changed. It cannot be copied.",
            ));
        }
        let copy = Proposal {
            id: ProposalId::generate(),
            thread_id: None,
            actor: source.actor,
            target: self.runtime(connection)?.target(),
            title: source.title,
            intent: source.intent,
            proposed_sql: source.proposed_sql,
            reverts: None,
            test_of: None,
            state: ProposalState::Draft,
            created_at: stamp(self.clock.now()),
        };
        self.add_proposal(&copy, None).await?;
        Ok(copy)
    }

    /// Keeps a new proposal and shows it.
    /// Refused when `most` drafts of the same program wait for a person already.
    pub(crate) async fn add_proposal(
        &self,
        proposal: &Proposal,
        most: Option<usize>,
    ) -> Result<(), ServiceError> {
        let stored = proposal.clone();
        let kept = self
            .db(move |db| {
                if let Some(most) = most {
                    let waiting = db.list_proposals(&stored.target.project_id)?;
                    let same = |p: &&Proposal| {
                        p.state == ProposalState::Draft
                            && p.actor.client_id() == stored.actor.client_id()
                    };
                    if waiting.iter().filter(same).count() >= most {
                        return Ok(false);
                    }
                }
                db.insert_proposal(&stored)?;
                Ok(true)
            })
            .await?;
        if !kept {
            return Err(ServiceError::new(
                ErrorCode::Busy,
                "Too many drafts of this program wait for a person. Ask them to discard some in Mirno.",
            ));
        }
        self.publish_proposal(proposal).await;
        Ok(())
    }
}
