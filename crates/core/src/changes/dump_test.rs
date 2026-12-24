//! Trying a change on a production dump before it is reviewed for production.
//!
//! A test is a proposal of its own, for the dump. It takes the same way as every other change and
//! writes to the dump only. What came of it is shown with the change it tries out. Nothing here
//! approves that one: starting a test even ends its preview.

use super::{
    preview::acted_on,
    states::{Step, may, may_be_saved},
    words,
};
use crate::{
    Service,
    runtime::ConnRuntime,
    util::{invalid, stamp},
};
use mirno_contracts::{
    Connection, ConnectionId, DumpTest, Environment, Proposal, ProposalId, ProposalState, Receipt,
    ReceiptState, RowChange, RowsCompared, ServiceError, TestOf,
};
use mirno_drivers::{ServerIdentity, SessionRole};
use mirno_policy::EnvironmentRules;
use std::{collections::HashSet, sync::Arc};

/// Whether a change for `rt` can be tried on a dump at all.
fn require_testable(change: &Proposal, rt: &ConnRuntime) -> Result<(), ServiceError> {
    if change.reverts.is_some() {
        return Err(invalid(
            "A revert is only for the database that was changed. It cannot be tested on a dump.",
        ));
    }
    if !EnvironmentRules::of(rt.seed.environment).production_like {
        return Err(invalid(
            "Only a change for production can be tested on a dump.",
        ));
    }
    if !may(&change.state, Step::LookUp) {
        return Err(acted_on());
    }
    Ok(())
}

fn is_dump_for(rt: &ConnRuntime, dump: &ConnRuntime) -> bool {
    dump.seed.environment == Environment::ProductionDump
        && dump.seed.project_id == rt.seed.project_id
        && dump.seed.dialect == rt.seed.dialect
}

fn compare(here: &[RowChange], in_test: &[RowChange]) -> RowsCompared {
    let mut compared = RowsCompared {
        same: 0,
        other_values: 0,
        only_here: 0,
        only_in_test: 0,
    };
    for row in here {
        match in_test.iter().find(|tested| tested.key == row.key) {
            Some(tested) if tested.before == row.before => compared.same += 1,
            Some(_) => compared.other_values += 1,
            None => compared.only_here += 1,
        }
    }
    let is_here = |tested: &RowChange| here.iter().any(|row| row.key == tested.key);
    for tested in in_test {
        compared.only_in_test += u32::from(!is_here(tested));
    }
    compared
}

impl Service {
    /// Drafts a change once more, for a dump. Nothing runs. An open test is used again.
    pub(crate) async fn test_on_dump(
        &self,
        id: &ProposalId,
        connection: &ConnectionId,
    ) -> Result<Proposal, ServiceError> {
        let change = self.proposal(id).await?;
        let rt = self.reviewed_runtime(&change)?;
        require_testable(&change, &rt)?;
        let dump = self.runtime(connection)?;
        if !is_dump_for(&rt, &dump) {
            return Err(invalid(
                "Choose a production dump of the same project and the same kind of database.",
            ));
        }
        // Whatever the test shows, production is looked at again before it is approved.
        self.expire(id).await?;
        let target = dump.target();
        let wanted = id.clone();
        let is_same = move |proposal: &Proposal| {
            let test = proposal.test_of.as_ref();
            test.is_some_and(|test| test.proposal_id == wanted)
        };
        let test = match self.open_proposal(&target, is_same).await? {
            Some(open) => open,
            None => {
                let test = Proposal {
                    id: ProposalId::generate(),
                    thread_id: None,
                    actor: change.actor,
                    target,
                    title: format!("Test: {}", change.title),
                    intent: change.intent,
                    proposed_sql: change.proposed_sql,
                    reverts: None,
                    test_of: Some(TestOf {
                        proposal_id: id.clone(),
                        snapshot_at: dump.seed.snapshot_at.clone(),
                    }),
                    state: ProposalState::Draft,
                    created_at: stamp(self.clock.now()),
                };
                self.add_proposal(&test, None).await?;
                test
            }
        };
        Ok(test)
    }

    /// The dumps a change can be tried on now.
    pub(super) fn dumps_for(&self, change: &Proposal) -> Result<Vec<Connection>, ServiceError> {
        let Ok(rt) = self.reviewed_runtime(change) else {
            return Ok(Vec::new());
        };
        if require_testable(change, &rt).is_err() {
            return Ok(Vec::new());
        }
        let connections = self.connections.all();
        let dumps = connections.iter().filter(|dump| is_dump_for(&rt, dump));
        Ok(dumps.map(|dump| dump.view()).collect())
    }

    /// The name of the connection that a tested change is meant for.
    pub(super) async fn meant_for(&self, test: &Proposal) -> Result<Option<String>, ServiceError> {
        let Some(TestOf { proposal_id, .. }) = &test.test_of else {
            return Ok(None);
        };
        let change = self.proposal(proposal_id).await?;
        Ok(Some(self.place_of(&change.target).await?.connection_name))
    }

    /// Why a test must not write to its dump: the dump is the database the change is meant for.
    /// Both databases are asked, so a connection set up under the wrong name is found. When the
    /// change was written for an earlier setup of its connection, nobody can say that any more.
    pub(super) async fn same_database(
        self: &Arc<Self>,
        test: &TestOf,
        dump: &ConnRuntime,
        identity: &ServerIdentity,
    ) -> Result<Option<String>, ServiceError> {
        let change = self.proposal(&test.proposal_id).await?;
        let rt = self.reviewed_runtime(&change)?;
        let _place = rt.place(SessionRole::Metadata).await?;
        let opened = self.open_db_session(&rt, SessionRole::Metadata).await;
        let session = opened.map_err(|error| ServiceError {
            message: format!(
                "Mirno first makes sure that {} is not {}, and could not. {}",
                dump.name(),
                rt.name(),
                error.message
            ),
            ..error
        })?;
        Ok((session.identity().has_same_data(identity)).then(|| {
            format!(
                "Mirno cannot tell {} and {} apart, so a test could change {}. An exact copy of a whole server looks the same.",
                dump.name(),
                rt.name(),
                rt.name()
            )
        }))
    }

    /// The tests of a change, newest first, without those a person discarded. On each dump they go
    /// back to the last one that was applied or may have been, so a later try does not hide what happened.
    pub(super) async fn tests_of(&self, change: &Proposal) -> Result<Vec<DumpTest>, ServiceError> {
        let project = change.target.project_id.clone();
        let proposals = self.db(move |db| db.list_proposals(&project)).await?;
        let mut answered = HashSet::new();
        let mut tests = Vec::new();
        for proposal in proposals {
            let is_test = proposal
                .test_of
                .as_ref()
                .is_some_and(|test| test.proposal_id == change.id);
            if !is_test
                || proposal.state == ProposalState::Discarded
                || answered.contains(&proposal.target.connection_id)
            {
                continue;
            }
            let receipt = self.receipt_of(&proposal).await?;
            let was_applied = |receipt: &Receipt| may_be_saved(receipt.state);
            if receipt.as_ref().is_some_and(was_applied) {
                answered.insert(proposal.target.connection_id.clone());
            }
            let compared = match (&change.state, &receipt) {
                (ProposalState::Previewed { plan, .. }, Some(receipt))
                    if receipt.state == ReceiptState::Committed =>
                {
                    let tested = self.tested_rows(receipt).await?;
                    tested.map(|tested| compare(&plan.rows, &tested))
                }
                _ => None,
            };
            tests.push(DumpTest {
                connection_name: self.place_of(&proposal.target).await?.connection_name,
                proposal,
                receipt,
                compared,
            });
        }
        Ok(tests)
    }

    /// The rows a test changed, while they are kept. Once the test was reverted, the revert has
    /// them.
    async fn tested_rows(&self, receipt: &Receipt) -> Result<Option<Vec<RowChange>>, ServiceError> {
        let (id, was_reverted) = match &receipt.reverted_by {
            Some(revert) => (revert, true),
            None => (&receipt.id, false),
        };
        Ok(self.way_back(id).await?.map(|kept| {
            let set = if was_reverted {
                kept.set.inverse()
            } else {
                kept.set
            };
            words::row_changes(&set)
        }))
    }
}
