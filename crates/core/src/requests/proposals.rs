use crate::{
    Service,
    util::{not_found, stamp},
};
use mirno_contracts::{ConnectionId, ErrorCode, Proposal, ProposalId, ProposalState, ServiceError};
use mirno_store::Moved;

/// The state after a person discards a proposal. A state in which something was or may have been
/// done to the database stays, because it is the record of that.
fn discarded(state: &ProposalState) -> Option<ProposalState> {
    match state {
        ProposalState::Draft
        | ProposalState::Previewed { .. }
        | ProposalState::Expired
        | ProposalState::Ineligible { .. }
        | ProposalState::Discarded => Some(ProposalState::Discarded),
        ProposalState::Executing
        | ProposalState::Committed { .. }
        | ProposalState::Conflict { .. }
        | ProposalState::Failed { .. }
        | ProposalState::OutcomeUnknown { .. } => None,
    }
}

impl Service {
    pub(super) async fn proposal(&self, id: &ProposalId) -> Result<Proposal, ServiceError> {
        let id = id.clone();
        self.db(move |db| db.get_proposal(&id))
            .await?
            .ok_or_else(|| not_found("proposal"))
    }

    pub(super) async fn discard_proposal(&self, id: &ProposalId) -> Result<Proposal, ServiceError> {
        let wanted = id.clone();
        match self
            .db(move |db| db.move_proposal(&wanted, discarded))
            .await?
            .ok_or_else(|| not_found("proposal"))?
        {
            Moved::Done(proposal) => {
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
        let copy = Proposal {
            id: ProposalId::generate(),
            thread_id: None,
            actor: source.actor,
            target: self.runtime(connection)?.target(),
            title: source.title,
            intent: source.intent,
            proposed_sql: source.proposed_sql,
            reverts: None,
            state: ProposalState::Draft,
            created_at: stamp(self.clock.now()),
        };
        self.add_proposal(&copy).await?;
        Ok(copy)
    }

    /// Keeps a new proposal and shows it.
    pub(crate) async fn add_proposal(&self, proposal: &Proposal) -> Result<(), ServiceError> {
        let stored = proposal.clone();
        self.db(move |db| db.insert_proposal(&stored)).await?;
        self.publish_proposal(proposal).await;
        Ok(())
    }
}
