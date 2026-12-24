use crate::{
    Actor, Cell, PreviewId, ProposalId, ReceiptId, ServiceError, TableRef, Target, ThreadId,
    contract,
};

contract! {
    #[derive(Eq)]
    pub struct NamedCell { pub column: String, pub value: Cell }
}

contract! {
    #[derive(Eq)]
    pub struct RowChange {
        pub key: Vec<NamedCell>,
        pub before: Vec<NamedCell>,
        pub after: Vec<NamedCell>,
        /// In a conflict, the columns outside the change that somebody changed. Empty when there is
        /// none or when it is not known.
        #[serde(default)]
        pub also_changed: Vec<String>,
    }
}

contract! {
    /// Typed plan produced by the engine. Model text never reaches the writer.
    #[derive(Eq)]
    pub struct ChangePlan {
        pub table: TableRef,
        pub key_columns: Vec<String>,
        pub changed_columns: Vec<String>,
        pub rows: Vec<RowChange>,
        /// Runs once for each row. Its values are the new ones of that row, then its key.
        pub sql: String,
        pub warnings: Vec<String>,
    }
}

contract! {
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum RecoveryCoverage {
        /// Holds only while the rows still match the recorded post-images.
        Revert { retention_days: u32 },
        None { reason: String },
    }
}

contract! {
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum ProposalState {
        /// Inert. Nothing has been resolved against the database.
        Draft,
        Previewed { preview_id: PreviewId, plan: ChangePlan, recovery: RecoveryCoverage, server: String, previewed_at: String, expires_at: String },
        Expired,
        Ineligible { reason: String },
        Discarded,
        Executing,
        Committed { receipt_id: ReceiptId },
        /// Confirmed that no rows were changed.
        Conflict { summary: String, rows: Vec<RowChange> },
        Failed { error: ServiceError },
        OutcomeUnknown { receipt_id: ReceiptId },
    }
}

contract! {
    /// Says that a proposal tries out another one on a production dump. What comes of it is
    /// evidence. It never approves the other one.
    #[derive(Eq)]
    pub struct TestOf {
        pub proposal_id: ProposalId,
        /// The day the dump was from when the test was started.
        pub snapshot_at: Option<String>,
    }
}

contract! {
    #[derive(Eq)]
    pub struct Proposal {
        pub id: ProposalId,
        pub thread_id: Option<ThreadId>,
        pub actor: Actor,
        pub target: Target,
        pub title: String,
        pub intent: String,
        pub proposed_sql: String,
        /// Set when this is the inverse of an earlier receipt.
        pub reverts: Option<ReceiptId>,
        /// Set when this is a test of another proposal on a production dump.
        pub test_of: Option<TestOf>,
        pub state: ProposalState,
        pub created_at: String,
    }
}

contract! {
    #[derive(Eq, Copy)]
    #[serde(rename_all = "camelCase")]
    pub enum ReceiptState { Pending, Committed, NotCommitted, Unknown }
}

contract! {
    /// What a read found after the answer to a commit was lost. Someone else could have written the
    /// same values, so it is evidence and not proof.
    #[derive(Eq)]
    pub struct OutcomeEvidence {
        pub checked_at: String,
        /// Rows that are as the change would have left them.
        pub new_values: u32,
        /// Rows that still hold the old values.
        pub old_values: u32,
        /// Rows that are neither, or are gone.
        pub other: u32,
    }
}

contract! {
    #[derive(Eq)]
    pub struct Receipt {
        pub id: ReceiptId,
        pub proposal_id: ProposalId,
        pub target: Target,
        pub title: String,
        pub rows: u32,
        pub state: ReceiptState,
        pub committed_at: Option<String>,
        pub recovery: RecoveryCoverage,
        pub recovery_expires_at: Option<String>,
        pub reverts: Option<ReceiptId>,
        pub reverted_by: Option<ReceiptId>,
        /// Only while the outcome is unknown, once somebody checked.
        pub evidence: Option<OutcomeEvidence>,
    }
}

contract! {
    /// Whether the cells of one column of a result can be edited.
    #[derive(Eq)]
    pub struct ColumnEditing {
        pub column_id: String,
        /// Whether the column takes NULL.
        pub nullable: bool,
        /// Why its cells cannot be edited, if so. A sentence for people.
        pub read_only: Option<String>,
        /// The only values it takes besides NULL, for a person to pick from. Empty when it takes
        /// others, or when they are not known.
        pub choices: Vec<String>,
    }
}

contract! {
    /// Whether a person can edit the cells of a result. An edit is kept in the window until it is
    /// drafted as a change, and the change needs a review like any other.
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum ResultEditing {
        /// Each row is one row of `table`. The columns are in the order of the result.
        Editable { table: TableRef, columns: Vec<ColumnEditing> },
        ReadOnly { reason: String },
    }
}

contract! {
    /// A new value for one cell of a result, as a person typed it. No value is NULL.
    #[derive(Eq)]
    pub struct CellEdit {
        /// Counted from zero, over the whole result.
        pub row: u32,
        pub column_id: String,
        pub value: Option<String>,
    }
}
