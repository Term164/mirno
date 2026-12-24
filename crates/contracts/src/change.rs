use crate::{
    Actor, Cell, ColumnType, PreviewId, ProposalId, ReceiptId, ServiceError, TableRef, Target,
    ThreadId, contract,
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
    /// What a change does to its rows. One change does one of them.
    #[derive(Eq, Copy, Default)]
    #[serde(rename_all = "camelCase")]
    pub enum ChangeAction {
        #[default]
        Update,
        /// The rows have no values before.
        Insert,
        /// The rows have no values after.
        Delete,
    }
}

contract! {
    /// Typed plan produced by the engine. Model text never reaches the writer.
    #[derive(Eq)]
    pub struct ChangePlan {
        #[serde(default)]
        pub action: ChangeAction,
        pub table: TableRef,
        pub key_columns: Vec<String>,
        pub changed_columns: Vec<String>,
        pub rows: Vec<RowChange>,
        /// Columns that the database fills in when it adds the rows, such as the next number of a
        /// key. The rows leave them out.
        #[serde(default)]
        pub filled_in: Vec<String>,
        /// Runs once for each row.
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
        #[serde(default)]
        pub action: ChangeAction,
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
    /// One column of a table, as a form for a new row asks for it.
    #[derive(Eq)]
    pub struct NewRowColumn {
        pub name: String,
        pub column_type: ColumnType,
        /// As the database spells it.
        pub database_type: String,
        pub nullable: bool,
        /// Whether the database fills it in when nothing is given.
        pub has_default: bool,
        /// See [`ColumnEditing::choices`].
        pub choices: Vec<String>,
    }
}

contract! {
    /// Whether rows can be added to the table behind a result, and deleted from it.
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum RowEditing {
        /// Every column of the table, also those the result leaves out.
        Allowed { columns: Vec<NewRowColumn> },
        Refused { reason: String },
    }
}

contract! {
    /// Whether a person can edit the cells of a result. An edit is kept in the window until it is
    /// drafted as a change, and the change needs a review like any other.
    #[derive(Eq)]
    #[serde(tag = "kind", rename_all = "camelCase", rename_all_fields = "camelCase", deny_unknown_fields)]
    pub enum ResultEditing {
        /// Each row is one row of `table`. The columns are in the order of the result.
        Editable { table: TableRef, columns: Vec<ColumnEditing>, rows: RowEditing },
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

contract! {
    /// The value of one column of a new row, as a person typed it. No value is NULL. A column that
    /// is left out gets what the database fills in.
    #[derive(Eq)]
    pub struct NewValue { pub column: String, pub value: Option<String> }
}
