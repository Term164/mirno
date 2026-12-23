//! Proposed changes.

use super::{Db, json, unjson};
use crate::StoreError;
use mirno_contracts::{ProjectId, Proposal, ProposalId, ProposalState};
use rusqlite::{OptionalExtension, params};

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
            "INSERT INTO proposals (id, project_id, created_at, json) VALUES (?1, ?2, ?3, mirno_seal('proposals.json', ?1, ?4))",
            params![
                proposal.id.as_str(),
                proposal.target.project_id.as_str(),
                proposal.created_at,
                json(proposal)?
            ],
        )?;
        Ok(())
    }

    /// The only way to change a proposal. `next` sees the state as it is stored and answers with
    /// the one that follows, or `None` when it may not change. Nothing can change the proposal in
    /// between, so of two callers that want to act on the same one, only one can. `None` when it does not exist.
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
        let Some(mut proposal) = self.get_proposal(id)? else {
            return Ok(None);
        };
        let Some(state) = next(&proposal.state) else {
            return Ok(Some(Moved::Refused(proposal)));
        };
        proposal.state = state;
        self.conn.execute(
            "UPDATE proposals SET json = mirno_seal('proposals.json', ?1, ?2) WHERE id = ?1",
            params![id.as_str(), json(&proposal)?],
        )?;
        Ok(Some(Moved::Done(proposal)))
    }

    pub fn get_proposal(&self, id: &ProposalId) -> Result<Option<Proposal>, StoreError> {
        let text = self
            .conn
            .query_row(
                "SELECT mirno_open('proposals.json', id, json) FROM proposals WHERE id = ?1",
                [id.as_str()],
                |r| r.get::<_, String>(0),
            )
            .optional()?;
        text.as_deref().map(unjson).transpose()
    }

    pub fn list_proposals(&self, project: &ProjectId) -> Result<Vec<Proposal>, StoreError> {
        let mut stmt = self.conn.prepare(
            "SELECT mirno_open('proposals.json', id, json) FROM proposals WHERE project_id = ?1 ORDER BY created_at DESC, id DESC",
        )?;
        let rows = stmt
            .query_map([project.as_str()], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        rows.iter().map(|t| unjson(t)).collect()
    }

    /// The proposals of every project.
    pub fn all_proposals(&self) -> Result<Vec<Proposal>, StoreError> {
        self.query(
            "SELECT mirno_open('proposals.json', id, json) AS json FROM proposals",
            [],
            |row| unjson(&row.get::<_, String>("json")?),
        )
    }
}
