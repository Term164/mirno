//! A change to data as fixed rows and values, the same for every engine.
//!
//! A [`ChangeSet`] is what a person reviews, what the writer applies and, turned around, what a
//! revert applies. It holds no condition and no expression, so nothing is looked up again.

use crate::{DriverError, ReadScope};
use async_trait::async_trait;
use mirno_contracts::{Cell, ErrorCode, TableRef};
use serde::{Deserialize, Serialize};
use std::{fmt, time::Duration};

/// A value exactly as the database holds it. A value that a person could not read in full, such
/// as a binary one, has no form here, so it cannot be part of a change.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", content = "v", rename_all = "camelCase")]
pub enum StoredValue {
    Null,
    Integer(i64),
    /// The bits of the number, so that it survives being written down.
    Real(u64),
    Text(String),
}

impl StoredValue {
    #[must_use]
    pub fn cell(&self) -> Cell {
        match self {
            Self::Null => Cell::Null,
            Self::Integer(v) => Cell::int(*v),
            Self::Real(bits) => Cell::Float {
                v: crate::cells::float_text(f64::from_bits(*bits)),
            },
            Self::Text(text) => Cell::text(text.clone()),
        }
    }
}

/// Values of rows do not belong in logs.
impl fmt::Debug for StoredValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Null => "Null",
            Self::Integer(_) => "Integer(hidden)",
            Self::Real(_) => "Real(hidden)",
            Self::Text(_) => "Text(hidden)",
        })
    }
}

/// Stands for every column of a row, so an edit of any of them is noticed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RowDigest(pub(crate) String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChangedRow {
    pub key: Vec<StoredValue>,
    /// The changed columns before and after, in the order of [`ChangeSet::changed_columns`].
    pub before: Vec<StoredValue>,
    pub after: Vec<StoredValue>,
    pub(crate) digest_before: RowDigest,
    pub(crate) digest_after: RowDigest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChangeSet {
    /// As the database spells it.
    pub table: TableRef,
    pub key_columns: Vec<String>,
    pub changed_columns: Vec<String>,
    /// Never empty. Every row differs before and after.
    pub rows: Vec<ChangedRow>,
    /// What the writer runs once for each row, with its new values and then its key.
    pub sql: String,
    /// Stands for the definition of the table. A change does not apply to another one.
    pub(crate) definition: String,
}

impl ChangeSet {
    /// The way back.
    #[must_use]
    pub fn inverse(&self) -> Self {
        let mut inverse = self.clone();
        for row in &mut inverse.rows {
            std::mem::swap(&mut row.before, &mut row.after);
            std::mem::swap(&mut row.digest_before, &mut row.digest_after);
        }
        inverse
    }
}

/// Rows and values to look up. The texts come from the SQL check of the policy crate.
#[derive(Debug, Clone)]
pub struct ChangeRequest {
    pub statement: mirno_policy::ChangeStatement,
    /// Columns that the conditions and new values must not read.
    pub scope: ReadScope,
    pub rows_max: u32,
    /// A longer text is not shown in full, so a change of it is refused.
    pub value_max_bytes: usize,
    pub timeout: Duration,
}

/// What a change means right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Resolved {
    Ready {
        set: ChangeSet,
        /// Rows that match and hold the new values already. They are not part of the set.
        unchanged: u32,
    },
    /// Mirno does not apply this change. A sentence for people, without a value of a row.
    Refused { reason: String },
}

/// How a row stands to a change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowState {
    Before,
    After,
    /// Somebody else changed it, or it is gone.
    Other,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RowNow {
    pub state: RowState,
    /// The changed columns as they are, or `None` when the row is gone.
    pub values: Option<Vec<Cell>>,
}

/// The rows of a set as they are, in its order.
#[derive(Debug, Clone, PartialEq)]
pub enum Compared {
    Rows(Vec<RowNow>),
    /// The table was changed, so the set does not describe it any more.
    TableChanged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteLimits {
    /// How long to wait for another program to let go of the database.
    pub lock: Duration,
    pub write: Duration,
    pub commit: Duration,
}

/// Why a change was not applied. Nothing of it is in the database.
#[derive(Debug, Clone, PartialEq)]
pub enum NotApplied {
    /// At least one row is not as it was reviewed.
    Conflict(Vec<RowNow>),
    TableChanged,
    Failed(DriverError),
}

impl From<DriverError> for NotApplied {
    fn from(error: DriverError) -> Self {
        Self::Failed(error)
    }
}

/// What is known after a commit was asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CommitOutcome {
    Committed,
    /// The database refused, and everything was rolled back.
    NotCommitted(DriverError),
    /// It ended without an answer, or with one that does not say. The change may be in the
    /// database or not.
    Unknown,
    /// No answer in time. The database is still at it, so [`ChangeWriter::last_answer`] waits.
    Unanswered,
}

/// A connection that can write one change, once. Dropping it before [`Self::commit`] undoes
/// everything.
#[async_trait]
pub trait ChangeWriter: Send {
    /// Locks, compares every row with the set, updates each by its key and reads it back. The
    /// transaction stays open.
    ///
    /// # Errors
    /// Says why nothing was applied. The transaction is rolled back then.
    async fn apply(&mut self) -> Result<(), NotApplied>;
    async fn commit(&mut self) -> CommitOutcome;
    /// After [`CommitOutcome::Unanswered`]: waits for as long as the database takes. Never answers
    /// [`CommitOutcome::Unanswered`] itself.
    async fn last_answer(self: Box<Self>) -> CommitOutcome;
}

/// Said by engines that cannot apply a reviewed change yet.
pub(crate) const NOT_ON_THIS_ENGINE: &str = "Mirno cannot apply changes on this kind of database yet. The draft can be copied and run elsewhere.";

pub(crate) fn not_on_this_engine() -> DriverError {
    DriverError::new(ErrorCode::CapabilityDisabled, NOT_ON_THIS_ENGINE)
}
