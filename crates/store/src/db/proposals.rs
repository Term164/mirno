//! Proposed changes.

use super::{CHANGE_FORMAT, Db, format, json};
use crate::StoreError;
use mirno_contracts::{ProjectId, Proposal, ProposalId, ProposalState};
use rusqlite::params;

/// What became of a proposal somebody wanted to change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Moved {
    Done(Proposal),
    /// The proposal as it is, unchanged.
    Refused(Proposal),
}

impl Db<'_> {
    pub fn insert_proposal(&self, proposal: &Proposal) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO proposals (id, project_id, created_at, format, json)
             VALUES (?1, ?2, ?3, ?4, mirno_seal('proposals.json', ?1, ?5))",
            params![
                proposal.id.as_str(),
                proposal.target.project_id.as_str(),
                proposal.created_at,
                CHANGE_FORMAT,
                json(proposal)?
            ],
        )?;
        Ok(())
    }

    /// The only way to change a proposal. `next` sees the state as it is stored and answers with
    /// the one that follows, or `None` when it may not change. Nothing can change the proposal in
    /// between, so of two callers that want to act on the same one, only one can.
    /// `None` when it does not exist or cannot be read.
    pub fn move_proposal(
        &self,
        id: &ProposalId,
        next: impl FnOnce(&ProposalState) -> Option<ProposalState>,
    ) -> Result<Option<Moved>, StoreError> {
        self.transaction(|db| db.move_proposal_within(id, next))
    }

    /// [`Self::move_proposal`] inside a transaction of the caller, together with other records.
    pub fn move_proposal_within(
        &self,
        id: &ProposalId,
        next: impl FnOnce(&ProposalState) -> Option<ProposalState>,
    ) -> Result<Option<Moved>, StoreError> {
        let Some(mut proposal) = format::if_readable(self.get_proposal(id))? else {
            return Ok(None);
        };
        let Some(state) = next(&proposal.state) else {
            return Ok(Some(Moved::Refused(proposal)));
        };
        proposal.state = state;
        self.conn.execute(
            "UPDATE proposals SET format = ?2, json = mirno_seal('proposals.json', ?1, ?3)
             WHERE id = ?1",
            params![id.as_str(), CHANGE_FORMAT, json(&proposal)?],
        )?;
        Ok(Some(Moved::Done(proposal)))
    }

    pub fn get_proposal(&self, id: &ProposalId) -> Result<Option<Proposal>, StoreError> {
        self.query_one(
            "SELECT format, mirno_open('proposals.json', id, json) AS json FROM proposals
             WHERE id = ?1",
            [id.as_str()],
            format::read,
        )
    }

    /// Newest first, as far as they can be read.
    pub fn list_proposals(&self, project: &ProjectId) -> Result<Vec<Proposal>, StoreError> {
        self.query_readable(
            "proposal",
            "SELECT format, mirno_open('proposals.json', id, json) AS json FROM proposals
             WHERE project_id = ?1 ORDER BY created_at DESC, id DESC",
            [project.as_str()],
            format::read,
        )
    }

    /// The proposals of every project from `at` and before, as far as they can be read.
    pub fn proposals_until(&self, at: &str) -> Result<Vec<Proposal>, StoreError> {
        self.query_readable(
            "proposal",
            "SELECT format, mirno_open('proposals.json', id, json) AS json FROM proposals
             WHERE created_at <= ?1",
            [at],
            format::read,
        )
    }

    /// The proposals of every project, as far as they can be read.
    pub fn all_proposals(&self) -> Result<Vec<Proposal>, StoreError> {
        self.query_readable(
            "proposal",
            "SELECT format, mirno_open('proposals.json', id, json) AS json FROM proposals",
            [],
            format::read,
        )
    }
}
