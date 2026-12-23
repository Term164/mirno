//! Writing a change down. A draft is text, and nothing in it is looked up in the database.

use crate::{
    Service,
    runtime::ConnRuntime,
    util::{invalid, stamp},
};
use mirno_contracts::{
    Actor, Classification, ConnectionId, Proposal, ProposalId, ProposalState, ServiceError,
};

/// The state after a person discards a proposal. A state in which something was or may have been
/// done to the database stays, because it is the record of that.
pub(crate) fn after_discard(state: &ProposalState) -> Option<ProposalState> {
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
    /// Keeps a change a person wrote. It needs the same review as one from an agent.
    pub(crate) async fn draft_change(
        &self,
        connection: &ConnectionId,
        title: &str,
        sql: String,
    ) -> Result<Proposal, ServiceError> {
        let rt = self.runtime(connection)?;
        let title = title.trim();
        if title.is_empty() {
            return Err(invalid("Give the change a name."));
        }
        match mirno_policy::classify(rt.seed.dialect, &sql) {
            Classification::Write { .. } => {}
            Classification::Read { .. } => {
                return Err(invalid(
                    "That statement only reads data. Run it in a query.",
                ));
            }
            Classification::Rejected { error } => return Err(error),
        }
        self.keep_draft(&rt, title.to_owned(), String::new(), sql)
            .await
    }

    /// Keeps SQL that was checked already, as a change of the person at the keyboard.
    pub(super) async fn keep_draft(
        &self,
        rt: &ConnRuntime,
        title: String,
        intent: String,
        sql: String,
    ) -> Result<Proposal, ServiceError> {
        let proposal = Proposal {
            id: ProposalId::generate(),
            thread_id: None,
            actor: Actor::Person,
            target: rt.target(),
            title,
            intent,
            proposed_sql: sql,
            reverts: None,
            test_of: None,
            state: ProposalState::Draft,
            created_at: stamp(self.clock.now()),
        };
        self.add_proposal(&proposal, None).await?;
        Ok(proposal)
    }
}
