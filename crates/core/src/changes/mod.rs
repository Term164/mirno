//! Changes to data: from a draft over a review and one approval to a receipt, and back.
//!
//! `docs/changes.md` describes the whole way. Every step has a module here:
//!
//! - [`draft`]: a change is written down. Nothing runs.
//! - [`edits`]: cells edited in a result, a new row or deleted rows are written down as one change.
//!   Nothing runs.
//! - [`preview`]: its rows and values are read and fixed.
//! - [`approve`]: a person approves exactly those, once, in a native dialog.
//! - [`apply`]: they are written, with the way back kept before the commit.
//! - [`journal`]: what became of it is written down, all in one place.
//! - [`dump_test`]: the same change is tried on a production dump first. What comes of it is shown
//!   with the change and never approves it.
//! - [`outcome`] and [`revert`]: what a person can do with a receipt.
//! - [`restart`]: what the last run left open.
//!
//! [`allowed`] says which kinds of change a connection takes, and [`states`] what may happen to a
//! change in each of its states.
//!
//! [`ReviewSession`] is what a window labelled `review` gets. It can look at a change and ask for
//! the approval. It is not reachable from [`crate::ClientSession`], and no agent tool leads here.

mod allowed;
mod apply;
mod approve;
mod draft;
mod dump_test;
mod edits;
mod journal;
mod outcome;
mod preview;
mod restart;
mod revert;
mod session;
mod states;
mod words;

pub(crate) use apply::write_rights;
pub use session::ReviewSession;
pub(crate) use states::{Step, after};

use crate::{Service, runtime::ConnRuntime, state::Serial, util::Guard};
use chrono::{DateTime, Utc};
use mirno_contracts::{
    Capabilities, Capability, ContentStorage, ErrorCode, PreviewId, ProposalId, ReceiptId,
    ServiceError, defaults::Changes,
};
use mirno_drivers::{ChangeSet, ServerIdentity};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::Duration,
};

/// Shown to an agent after its draft was saved.
pub(crate) const DRAFT_ONLY: &str =
    "Nothing was changed. Only a person can review the draft in Mirno and apply it.";

/// The rows and values a person looked at. Kept in memory only, so none of it outlives the run,
/// and an approval can take it out once.
pub(crate) struct Preview {
    pub id: PreviewId,
    /// The connection as it was. A changed endpoint, credential, environment or restriction makes
    /// a new runtime, and this one is retired then.
    pub rt: Arc<ConnRuntime>,
    pub identity: ServerIdentity,
    pub set: ChangeSet,
    pub warnings: Vec<String>,
    pub reverts: Option<ReceiptId>,
    pub expires_at: DateTime<Utc>,
}

/// Where a proposal is on the way to its approval.
enum Look {
    /// Its rows are being looked up. The id tells one look from the next.
    Running(PreviewId),
    Done(Arc<Preview>),
}

/// Everything the service keeps for changes. One per service.
pub(crate) struct ChangesState {
    pub limits: Changes,
    /// The newest look at each proposal. Ending a preview also ends the look that would give one.
    looks: Mutex<HashMap<ProposalId, Look>>,
    /// Held while a person is asked about a change.
    asking: tokio::sync::Mutex<()>,
    /// Changes whose commit did not answer in time and is still running.
    running: Mutex<HashSet<ReceiptId>>,
}

impl ChangesState {
    pub(crate) fn new(limits: Changes) -> Self {
        Self {
            limits,
            looks: Mutex::default(),
            asking: tokio::sync::Mutex::default(),
            running: Mutex::default(),
        }
    }

    /// While the database is still at a commit, the rows say nothing about how it ends, and the
    /// way back may be needed.
    fn require_ended(&self, receipt: &ReceiptId) -> Result<(), ServiceError> {
        if self.running.guard().contains(receipt) {
            return Err(ServiceError::new(
                ErrorCode::Busy,
                "The database is still working on this change. The outcome appears here when it answers.",
            ));
        }
        Ok(())
    }

    /// Never waits: a second dialog on top of the first one could be answered by mistake.
    fn begin_asking(&self) -> Result<Serial<'_>, ServiceError> {
        Serial::try_take(&self.asking).ok_or_else(|| {
            ServiceError::new(
                ErrorCode::Busy,
                "Mirno is already asking about a change. Answer that first.",
            )
        })
    }

    /// Starts to look a proposal up. An earlier preview of it, or look at it, is over.
    fn begin_look(&self, proposal: &ProposalId) -> PreviewId {
        let look = PreviewId::generate();
        let mut looks = self.looks.guard();
        looks.insert(proposal.clone(), Look::Running(look.clone()));
        look
    }

    /// Whether nothing ended this look since it began.
    fn is_looking(&self, proposal: &ProposalId, look: &PreviewId) -> bool {
        matches!(self.looks.guard().get(proposal), Some(Look::Running(id)) if id == look)
    }

    /// Keeps what a look found, unless it was ended. Says whether it was kept.
    fn keep_preview(&self, proposal: &ProposalId, look: &PreviewId, preview: Arc<Preview>) -> bool {
        let mut looks = self.looks.guard();
        let wanted = matches!(looks.get(proposal), Some(Look::Running(id)) if id == look);
        if wanted {
            looks.insert(proposal.clone(), Look::Done(preview));
        }
        wanted
    }

    fn preview(&self, proposal: &ProposalId, id: &PreviewId) -> Option<Arc<Preview>> {
        match self.looks.guard().get(proposal) {
            Some(Look::Done(preview)) if preview.id == *id => Some(Arc::clone(preview)),
            _ => None,
        }
    }

    /// Takes the preview out, so of two approvals only one gets it.
    fn take_preview(&self, proposal: &ProposalId, id: &PreviewId) -> Option<Arc<Preview>> {
        let mut looks = self.looks.guard();
        let found = match looks.get(proposal) {
            Some(Look::Done(preview)) if preview.id == *id => Arc::clone(preview),
            _ => return None,
        };
        looks.remove(proposal);
        Some(found)
    }

    pub(crate) fn end_preview(&self, proposal: &ProposalId) {
        self.looks.guard().remove(proposal);
    }

    /// Ends the previews that would take back this change, because they hold what it wrote.
    fn end_reverts_of(&self, receipt: &ReceiptId) -> Vec<ProposalId> {
        self.end_where(|preview| preview.reverts.as_ref() == Some(receipt))
    }

    fn end_where(&self, over: impl Fn(&Preview) -> bool) -> Vec<ProposalId> {
        let mut looks = self.looks.guard();
        let ended: Vec<ProposalId> = looks
            .iter()
            .filter(|(_, look)| matches!(look, Look::Done(preview) if over(preview)))
            .map(|(id, _)| id.clone())
            .collect();
        for id in &ended {
            looks.remove(id);
        }
        ended
    }

    fn read_timeout(&self) -> Duration {
        Duration::from_millis(self.limits.read_timeout_ms)
    }
}

impl Service {
    /// Why no change can be applied at all, if so.
    fn changes_off(&self) -> Option<&'static str> {
        match self.store.content() {
            ContentStorage::Kept | ContentStorage::SetAside { .. } => None,
            ContentStorage::SessionOnly { .. } => Some(
                "Mirno cannot keep the way back from a change encrypted on this computer, so it does not change data.",
            ),
        }
    }

    /// What a session can do, and whether Mirno itself lets it.
    pub(crate) fn with_changes(&self, rt: &ConnRuntime, mut found: Capabilities) -> Capabilities {
        // What the server itself cannot do is the better reason.
        let without_account = || {
            let can_write = found.transactional_writes.reason().is_none();
            can_write.then(|| rt.change_access().err()).flatten()
        };
        if let Some(reason) = self.changes_off().or_else(without_account) {
            found.transactional_writes = Capability::disabled(reason);
            found.recovery = Capability::disabled(reason);
        }
        found
    }
}
