//! What may happen to a change in each of its states. Every rule about that is in this file.
//!
//! [`allowed`] is the table. It has a row for each state, so a new one does not compile until
//! somebody decided what may happen to it.

use mirno_contracts::{ProposalState, ReceiptId, ReceiptState};

/// Something that a state allows or not.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    /// Its rows are read, for the first time or again.
    LookUp,
    /// Its preview ends. The rows and values were only in memory.
    Expire,
    /// The rows that were shown are written.
    Execute,
    /// It ends before a commit was asked for, so nothing of it is in the database.
    EndUnapplied,
    /// What became of the commit is written down. A lost answer can still be settled later.
    Close,
    /// The values of rows that it shows are not kept any longer.
    LetGo,
    /// A person puts it away.
    Discard,
    /// A person goes on with it instead of drafting the same one again.
    GoOn,
}

fn allowed(state: &ProposalState) -> &'static [Step] {
    use Step::{Close, Discard, EndUnapplied, Execute, Expire, GoOn, LetGo, LookUp};
    match state {
        ProposalState::Draft | ProposalState::Expired | ProposalState::Ineligible { .. } => {
            &[LookUp, Discard, GoOn]
        }
        ProposalState::Previewed { .. } => &[LookUp, Expire, Execute, Discard, GoOn],
        ProposalState::Executing => &[EndUnapplied, Close, GoOn],
        // They ended without a change, so they can be tried again. They stay as the record of it.
        ProposalState::Conflict { .. } => &[LookUp, LetGo, GoOn],
        ProposalState::Failed { .. } => &[LookUp, GoOn],
        ProposalState::OutcomeUnknown { .. } => &[Close],
        ProposalState::Committed { .. } => &[],
        ProposalState::Discarded => &[Discard],
    }
}

pub(crate) fn may(state: &ProposalState, step: Step) -> bool {
    allowed(state).contains(&step)
}

/// `next`, when the state allows the step. For the store, which asks what follows a state.
pub(crate) fn after(
    state: &ProposalState,
    step: Step,
    next: impl FnOnce() -> ProposalState,
) -> Option<ProposalState> {
    may(state, step).then(next)
}

/// The receipt of a change that was or may have been saved.
pub(super) fn receipt_of(state: &ProposalState) -> Option<&ReceiptId> {
    match state {
        ProposalState::Committed { receipt_id } | ProposalState::OutcomeUnknown { receipt_id } => {
            Some(receipt_id)
        }
        ProposalState::Draft
        | ProposalState::Previewed { .. }
        | ProposalState::Expired
        | ProposalState::Ineligible { .. }
        | ProposalState::Discarded
        | ProposalState::Executing
        | ProposalState::Conflict { .. }
        | ProposalState::Failed { .. } => None,
    }
}

/// Whether nobody knows yet what became of a change.
pub(super) fn is_open(receipt: ReceiptState) -> bool {
    match receipt {
        ReceiptState::Pending | ReceiptState::Unknown => true,
        ReceiptState::Committed | ReceiptState::NotCommitted => false,
    }
}

/// Whether a change is in the database, or may be.
pub(super) fn may_be_saved(receipt: ReceiptState) -> bool {
    match receipt {
        ReceiptState::Pending | ReceiptState::Unknown | ReceiptState::Committed => true,
        ReceiptState::NotCommitted => false,
    }
}
