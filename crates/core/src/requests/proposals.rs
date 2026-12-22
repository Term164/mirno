use crate::{
    Service,
    util::{not_found, stamp},
};
use mirno_contracts::{ConnectionId, ErrorCode, Proposal, ProposalId, ProposalState, ServiceError};

impl Service {
    pub(super) async fn proposal(&self, id: &ProposalId) -> Result<Proposal, ServiceError> {
        let id = id.clone();
        self.db(move |db| db.get_proposal(&id))
            .await?
            .ok_or_else(|| not_found("proposal"))
    }

    pub(super) async fn discard_proposal(&self, id: &ProposalId) -> Result<Proposal, ServiceError> {
        let mut proposal = self.proposal(id).await?;
        match proposal.state {
            ProposalState::Draft
            | ProposalState::Previewed { .. }
            | ProposalState::Expired
            | ProposalState::Ineligible { .. }
            | ProposalState::Discarded => proposal.state = ProposalState::Discarded,
            _ => {
                return Err(ServiceError::new(
                    ErrorCode::Conflict,
                    "This proposal has already been acted on and cannot be discarded.",
                ));
            }
        }
        self.save_proposal(&proposal).await?;
        Ok(proposal)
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
        self.save_proposal(&copy).await?;
        Ok(copy)
    }

    pub(crate) async fn save_proposal(&self, proposal: &Proposal) -> Result<(), ServiceError> {
        let stored = proposal.clone();
        self.db(move |db| db.put_proposal(&stored)).await?;
        self.publish_proposal(proposal).await;
        Ok(())
    }
}
