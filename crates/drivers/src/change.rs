//! A change to data as fixed rows and values, the same for every engine.
//!
//! A [`ChangeSet`] is what a person reviews, what the writer applies and, turned around, what a
//! revert applies. It holds no condition and no expression, so nothing is looked up again.

pub(crate) mod common;
pub(crate) mod server_writer;
pub(crate) mod table;

use crate::{DriverError, ReadScope};
use async_trait::async_trait;
use mirno_contracts::{Cell, ChangeAction, ColumnType, TableRef};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fmt::{self, Write as _},
    time::Duration,
};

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
    /// What the engine itself writes for a value of this kind and reads back as the same value.
    /// For engines whose columns have more types than the others here.
    Typed {
        kind: ColumnType,
        text: String,
    },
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
            Self::Typed { kind, text } => typed_cell(*kind, text),
        }
    }
}

/// How PostgreSQL writes `true`. It is the only engine here with a type for it.
const POSTGRES_TRUE: &str = "t";

/// The cell a query of the same value gives, made from the text a server writes for it.
fn typed_cell(kind: ColumnType, text: &str) -> Cell {
    let v = text.to_owned();
    match kind {
        ColumnType::Bool => Cell::Bool {
            v: text == POSTGRES_TRUE,
        },
        ColumnType::Int => Cell::Int { v },
        ColumnType::Decimal => Cell::Decimal { v },
        ColumnType::Float => Cell::Float { v },
        ColumnType::Json => Cell::Json { v },
        ColumnType::Date => Cell::Date { v },
        ColumnType::Time => Cell::Time { v },
        ColumnType::Timestamp => timestamp_cell(text),
        ColumnType::Uuid => Cell::Uuid { v },
        ColumnType::Text | ColumnType::Bytes | ColumnType::Unknown => Cell::text(v),
    }
}

/// `2026-12-23 09:00:00+00` as `2026-12-23T09:00:00Z`. Years that ISO 8601 has no plain form for
/// stay as the server writes them.
fn timestamp_cell(text: &str) -> Cell {
    let zoned = text.contains("+00");
    let plain = text.as_bytes().get(10) == Some(&b' ') && !text.ends_with("BC");
    Cell::Timestamp {
        v: if plain {
            text.replacen(' ', "T", 1).replace("+00", "Z")
        } else {
            text.to_owned()
        },
        zoned,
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
            Self::Typed { .. } => "Typed(hidden)",
        })
    }
}

/// Stands for every column of a row, so an edit of any of them is noticed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RowDigest(pub(crate) String);

impl RowDigest {
    /// Stands for no row at all. A digest of a row is never this short.
    pub(crate) fn gone() -> Self {
        Self("gone".to_owned())
    }

    /// Stands for a row that is known only once the database has added it.
    pub(crate) fn open() -> Self {
        Self("open".to_owned())
    }

    pub(crate) fn finish(hash: Sha256) -> Self {
        Self(hex(&hash.finalize()))
    }
}

/// A short mark for each compared column of a row, in their order. They only tell a person which
/// column is another one now. Whether a row is as it was is decided by its [`RowDigest`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ColumnMarks(Vec<String>);

impl ColumnMarks {
    /// Long enough to notice another value, too short to stand for the value itself.
    const CHARS: usize = 8;

    pub(crate) fn new<'a>(marks: impl Iterator<Item = &'a str>) -> Self {
        Self(
            marks
                .map(|mark| mark.chars().take(Self::CHARS).collect())
                .collect(),
        )
    }

    fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The columns of `names` that `now` marks otherwise.
    pub(crate) fn changed(&self, now: &Self, names: &[String]) -> Vec<String> {
        self.0
            .iter()
            .zip(&now.0)
            .zip(names)
            .filter(|((then, now), _)| then != now)
            .map(|(_, name)| name.clone())
            .collect()
    }
}

/// What stands for a row: all of it, and each of its compared columns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RowPrint {
    pub digest: RowDigest,
    pub columns: ColumnMarks,
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::new(), |mut text, byte| {
        let _ = write!(text, "{byte:02x}");
        text
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChangedRow {
    pub key: Vec<StoredValue>,
    /// The changed columns before and after, in the order of [`ChangeSet::changed_columns`]. A row
    /// that is added has none before, and one that is deleted has none after.
    pub before: Vec<StoredValue>,
    pub after: Vec<StoredValue>,
    pub(crate) digest_before: RowDigest,
    pub(crate) digest_after: RowDigest,
    /// See [`ColumnMarks`]. Empty in a change that was kept before they were.
    #[serde(default, skip_serializing_if = "ColumnMarks::is_empty")]
    pub(crate) columns_before: ColumnMarks,
    #[serde(default, skip_serializing_if = "ColumnMarks::is_empty")]
    pub(crate) columns_after: ColumnMarks,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ChangeSet {
    #[serde(default, skip_serializing_if = "is_update")]
    pub action: ChangeAction,
    /// As the database spells it.
    pub table: TableRef,
    pub key_columns: Vec<String>,
    /// For rows that are added or deleted these are all the columns besides the key, so that every
    /// row can be put back whole.
    pub changed_columns: Vec<String>,
    /// Columns of rows to add that are left to the database, such as the next number of a key. The
    /// rows hold NULL there, which stands for nothing. Empty once the rows were added.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filled_in: Vec<String>,
    /// Never empty. Every row differs before and after.
    pub rows: Vec<ChangedRow>,
    /// What the writer runs once for each row, with the values of [`Self::parameters`].
    pub sql: String,
    /// What takes one row of an added or deleted set back. An update is its own way back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) inverse_sql: Option<String>,
    /// Stands for the definition of the table. A change does not apply to another one.
    pub(crate) definition: String,
    /// The columns the digests stand for, on an engine where an account may be kept from reading
    /// some. Empty when that is every column.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) compared_columns: Vec<String>,
    /// Columns declared as booleans on an engine that keeps them as numbers.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) booleans: Vec<String>,
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde calls it with a reference"
)]
fn is_update(action: &ChangeAction) -> bool {
    *action == ChangeAction::Update
}

impl ChangeSet {
    /// What [`Self::sql`] takes for one row, in its order.
    pub(crate) fn parameters<'a>(&'a self, row: &'a ChangedRow) -> Vec<&'a StoredValue> {
        match self.action {
            ChangeAction::Update => row.after.iter().chain(&row.key).collect(),
            ChangeAction::Delete => row.key.iter().collect(),
            ChangeAction::Insert => {
                let names = self.key_columns.iter().chain(&self.changed_columns);
                names
                    .zip(row.key.iter().chain(&row.after))
                    .filter(|(name, _)| !self.filled_in.contains(name))
                    .map(|(_, value)| value)
                    .collect()
            }
        }
    }

    /// Whether the database gives a key to the rows, so that nobody knows them by it yet.
    pub(crate) fn gives_keys(&self) -> bool {
        table::gives_keys(&self.key_columns, &self.filled_in)
    }

    /// A value of a column as a result shows it. Any number but 0 and 1 stays a number.
    #[must_use]
    pub fn typed(&self, column: &str, cell: Cell) -> Cell {
        match cell {
            Cell::Int { v } if matches!(v.as_str(), "0" | "1") && self.is_boolean(column) => {
                Cell::Bool { v: v == "1" }
            }
            cell => cell,
        }
    }

    fn is_boolean(&self, column: &str) -> bool {
        self.booleans.iter().any(|name| name == column)
    }

    /// The way back.
    #[must_use]
    pub fn inverse(&self) -> Self {
        let mut inverse = self.clone();
        if let Some(sql) = &mut inverse.inverse_sql {
            std::mem::swap(sql, &mut inverse.sql);
        }
        inverse.action = match self.action {
            ChangeAction::Update => ChangeAction::Update,
            ChangeAction::Insert => ChangeAction::Delete,
            ChangeAction::Delete => ChangeAction::Insert,
        };
        for row in &mut inverse.rows {
            std::mem::swap(&mut row.before, &mut row.after);
            std::mem::swap(&mut row.digest_before, &mut row.digest_after);
            std::mem::swap(&mut row.columns_before, &mut row.columns_after);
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
        set: Box<ChangeSet>,
        /// Rows that match and hold the new values already. They are not part of the set.
        unchanged: u32,
        /// What a person should know before approving. Sentences without a value of a row.
        notes: Vec<String>,
    },
    /// Mirno does not apply this change. A sentence for people, without a value of a row.
    Refused { reason: String },
}

impl Resolved {
    pub(crate) fn refused(reason: impl Into<String>) -> Self {
        Self::Refused {
            reason: reason.into(),
        }
    }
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
    /// The columns that are not as they were before the change, by name. Empty when that is not
    /// known, and when the row is gone.
    pub changed: Vec<String>,
}

/// The rows of a set as they are, in its order.
#[derive(Debug, Clone, PartialEq)]
pub enum Compared {
    Rows(Vec<RowNow>),
    /// The table was changed, so the set does not describe it any more.
    TableChanged,
}

/// How far the account for changes, and the change it writes, may go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WriteRights {
    /// Only update rows. An account that could add or delete some is refused.
    UpdateRows,
    /// Also add and delete rows.
    EveryRow,
}

impl WriteRights {
    /// # Errors
    /// Fails for a change that goes further.
    pub(crate) fn cover(self, action: ChangeAction) -> Result<(), DriverError> {
        if self == Self::EveryRow || action == ChangeAction::Update {
            return Ok(());
        }
        Err(DriverError::new(
            mirno_contracts::ErrorCode::CapabilityDisabled,
            "This connection only allows updates of rows.",
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WriteLimits {
    /// How long to wait for another program to let go of the database.
    pub lock: Duration,
    pub write: Duration,
    pub commit: Duration,
    /// How much of a value is shown when a row changed between the review and the approval.
    pub value_max_bytes: usize,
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
    /// Locks, compares every row with the set, changes each by its key and reads it back. The
    /// transaction stays open. Gives the change as it was made: rows that were added have their
    /// keys and every value that the database filled in, so it can be taken back exactly.
    ///
    /// # Errors
    /// Says why nothing was applied. The transaction is rolled back then.
    async fn apply(&mut self) -> Result<ChangeSet, NotApplied>;
    async fn commit(&mut self) -> CommitOutcome;
    /// After [`CommitOutcome::Unanswered`]: waits for as long as the database takes. Never answers
    /// [`CommitOutcome::Unanswered`] itself.
    async fn last_answer(self: Box<Self>) -> CommitOutcome;
}

/// Why a server of another version is only read.
pub(crate) fn only_tested_on<const N: usize>(engine: &str, versions: [String; N]) -> String {
    format!(
        "Changing data was only tested on {engine} {}. This server runs another version, so Mirno only reads here.",
        versions.join(" and ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typed(kind: ColumnType, text: &str) -> Cell {
        StoredValue::Typed {
            kind,
            text: text.to_owned(),
        }
        .cell()
    }

    #[test]
    fn a_typed_value_looks_like_the_same_value_in_a_result() {
        let at = |v: &str, zoned| Cell::Timestamp {
            v: v.to_owned(),
            zoned,
        };
        for (text, cell) in [
            ("2026-12-23 09:00:00+00", at("2026-12-23T09:00:00Z", true)),
            ("2026-12-23 09:00:00.5", at("2026-12-23T09:00:00.5", false)),
            (
                "0044-03-15 00:00:00 BC",
                at("0044-03-15 00:00:00 BC", false),
            ),
            ("infinity", at("infinity", false)),
        ] {
            assert_eq!(typed(ColumnType::Timestamp, text), cell);
        }
        assert_eq!(typed(ColumnType::Bool, "t"), Cell::Bool { v: true });
        assert_eq!(typed(ColumnType::Bool, "f"), Cell::Bool { v: false });
        assert_eq!(typed(ColumnType::Text, "x"), Cell::text("x"));
    }

    #[test]
    fn a_kept_change_from_before_typed_values_is_still_read() {
        let kept = r#"{"table":{"schema":"main","name":"t"},"keyColumns":["id"],"changedColumns":["a"],
            "rows":[{"key":[{"t":"integer","v":1}],"before":[{"t":"null"}],"after":[{"t":"text","v":"x"}],
            "digestBefore":"a","digestAfter":"b"}],"sql":"","definition":"d"}"#;
        let set: Result<ChangeSet, _> = serde_json::from_str(kept);
        assert!(set.is_ok_and(|set| set.compared_columns.is_empty()));
    }
}
