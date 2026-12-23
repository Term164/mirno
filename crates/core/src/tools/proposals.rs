use super::Done;
use crate::{
    Service,
    state::TurnCtx,
    util::{invalid, stamp},
    writes,
};
use mirno_contracts::{
    Actor, Classification, ConnectionId, MessagePart, Proposal, ProposalId, ProposalState,
    ServiceError, ToolOutput, ToolView,
};
use std::sync::Arc;

pub(super) struct Draft {
    pub title: String,
    pub intent: String,
    pub sql: String,
}

impl Service {
    /// Keeps a change as an inert draft. Nothing in it is resolved against the database.
    pub(super) async fn propose_change(
        self: &Arc<Self>,
        actor: &Actor,
        turn: Option<&TurnCtx>,
        connection: &ConnectionId,
        draft: Draft,
    ) -> Result<Done, ServiceError> {
        let rt = self.scoped_runtime(actor, connection).await?;
        match mirno_policy::classify(rt.seed.dialect, &draft.sql) {
            Classification::Write { .. } => {}
            Classification::Read { .. } => {
                return Err(invalid(
                    "That statement only reads data. Use run_read_query for it.",
                ));
            }
            Classification::Rejected { error } => return Err(error),
        }
        let proposal = Proposal {
            id: ProposalId::generate(),
            thread_id: actor.thread_id().cloned(),
            actor: actor.clone(),
            target: rt.target(),
            title: draft.title.trim().to_owned(),
            intent: draft.intent,
            proposed_sql: draft.sql,
            reverts: None,
            state: ProposalState::Draft,
            created_at: stamp(self.clock.now()),
        };
        let most = actor
            .client_id()
            .is_some()
            .then_some(self.clients.limits.drafts_max);
        self.add_proposal(&proposal, most).await?;
        if let Some(turn) = turn {
            self.push_part(
                turn,
                MessagePart::Proposal {
                    proposal_id: proposal.id.clone(),
                    title: proposal.title.clone(),
                },
            )
            .await;
        }
        Ok(Done {
            summary: "Drafted 1 change proposal".to_owned(),
            detail: Some(proposal.title.clone()),
            output: ToolOutput {
                text: format!(
                    "Saved a draft proposal ({}). {}",
                    proposal.id,
                    writes::DRAFT_ONLY
                ),
                view: Some(ToolView::Proposal {
                    proposal_id: proposal.id,
                    title: proposal.title,
                }),
                ticket: None,
            },
        })
    }
}
