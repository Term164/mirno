//! What a change says about its table, and what becomes of rows that are added or deleted whole.
//! An engine reads its table and its rows in its own way. The rest is the same on all of them.

use super::common::{Facts, Standing, Unfit, cannot_write, not_as_reviewed};
use super::{
    ChangeSet, ChangedRow, ColumnMarks, NotApplied, RowDigest, RowNow, RowPrint, RowState,
    StoredValue,
};
use crate::{DriverError, messages::change as say};
use mirno_contracts::{ChangeAction, TableRef};

/// A table that an engine found fit for a change, and the SQL that writes one row of it.
pub(crate) trait Table {
    /// Some columns of the table.
    type Chosen;

    fn name(&self) -> &TableRef;
    fn key_names(&self) -> Vec<String>;
    fn chosen_names(&self, chosen: &Self::Chosen) -> Vec<String>;

    /// Columns declared as booleans on an engine that keeps them as numbers.
    fn booleans(&self) -> Vec<String> {
        Vec::new()
    }

    /// Writes the chosen columns of one row, new values first and then the key.
    fn update_row(&self, chosen: &Self::Chosen) -> String;

    /// Adds one row, the key first and then the other columns in the order of the table. Those the
    /// database fills in are left out.
    fn insert_row(&self, filled_in: &[String]) -> String;

    /// Deletes one row by its key.
    fn delete_row(&self) -> String;

    /// What the writer runs once for each row.
    fn write_row(
        &self,
        action: ChangeAction,
        chosen: &Self::Chosen,
        filled_in: &[String],
    ) -> String {
        match action {
            ChangeAction::Update => self.update_row(chosen),
            ChangeAction::Insert => self.insert_row(filled_in),
            ChangeAction::Delete => self.delete_row(),
        }
    }

    /// What a set says about this table. `chosen` are the columns that an update writes, and every
    /// column besides the key when rows are added or deleted.
    fn facts(
        &self,
        action: ChangeAction,
        chosen: &Self::Chosen,
        filled_in: Vec<String>,
        looked: Looked,
    ) -> Facts {
        Facts {
            action,
            table: self.name().clone(),
            key_columns: self.key_names(),
            changed_columns: self.chosen_names(chosen),
            sql: self.write_row(action, chosen, &filled_in),
            inverse_sql: match action {
                ChangeAction::Update => None,
                ChangeAction::Insert => Some(self.delete_row()),
                ChangeAction::Delete => Some(self.insert_row(&[])),
            },
            filled_in,
            definition: looked.definition,
            compared_columns: looked.compared,
            booleans: self.booleans(),
        }
    }
}

/// What the review looked at, to be found the same when the change is written.
pub(crate) struct Looked {
    /// See [`ChangeSet::definition`].
    pub definition: String,
    /// Empty when the digests stand for every column.
    pub compared: Vec<String>,
}

/// A foreign key to a table, as a question whether a row of another table refers to a row of it.
pub(crate) struct Referrer {
    /// As people read it.
    pub table: String,
    /// Whether it is the same table.
    pub own: bool,
    /// Takes the key of the row.
    pub sql: String,
}

/// A row with every column besides its key.
pub(crate) struct WholeRow {
    /// Or why they cannot be shown or put back.
    pub values: Result<Vec<StoredValue>, Unfit>,
    pub print: RowPrint,
}

impl From<Standing> for WholeRow {
    fn from(row: Standing) -> Self {
        Self {
            values: row.before,
            print: row.marks.print(),
        }
    }
}

/// The rows with these `keys`, which a change deletes. They are kept whole.
pub(crate) fn deleted_rows(
    keys: impl IntoIterator<Item = Vec<StoredValue>>,
    found: impl IntoIterator<Item = Option<WholeRow>>,
    bytes_max: usize,
) -> Result<Vec<ChangedRow>, Unfit> {
    keys.into_iter()
        .zip(found)
        .map(|(key, row)| {
            let row = row.ok_or_else(|| Unfit(say::KEY_NOT_ONE_ROW.to_owned()))?;
            let before = row
                .values
                .map_err(|_| Unfit(say::not_put_back(bytes_max)))?;
            Ok(ChangedRow {
                key,
                before,
                after: Vec::new(),
                digest_before: row.print.digest,
                digest_after: RowDigest::gone(),
                columns_before: row.print.columns,
                columns_after: ColumnMarks::default(),
            })
        })
        .collect()
}

impl Facts {
    /// A row that this change adds, with `values` for the columns `given`. What it looks like is
    /// known once it was added.
    pub fn new_row(&self, given: &[String], values: &[StoredValue]) -> ChangedRow {
        ChangedRow {
            key: picked(&self.key_columns, given, values),
            before: Vec::new(),
            after: picked(&self.changed_columns, given, values),
            digest_before: RowDigest::gone(),
            digest_after: RowDigest::open(),
            columns_before: ColumnMarks::default(),
            columns_after: ColumnMarks::default(),
        }
    }

    /// Whether the database gives a key to the rows, so that nobody can look for them yet.
    pub fn gives_keys(&self) -> bool {
        gives_keys(&self.key_columns, &self.filled_in)
    }
}

pub(crate) fn gives_keys(key_columns: &[String], filled_in: &[String]) -> bool {
    key_columns.iter().any(|name| filled_in.contains(name))
}

/// The values of the columns `wanted` out of `values`, which stand for the columns `names`. A column
/// without one is NULL.
fn picked(wanted: &[String], names: &[String], values: &[StoredValue]) -> Vec<StoredValue> {
    wanted
        .iter()
        .map(|name| {
            let at = names.iter().position(|other| other == name);
            at.and_then(|at| values.get(at))
                .cloned()
                .unwrap_or(StoredValue::Null)
        })
        .collect()
}

/// The set `reviewed` with its rows as they are after they were added: `keys` are what they are
/// known by now, and `found` is what was read with them. `sql` adds such a row with every column.
///
/// # Errors
/// Fails when a value that was reviewed, or a whole row that was, is another one now.
pub(crate) fn as_added(
    reviewed: &ChangeSet,
    keys: Vec<Vec<StoredValue>>,
    found: Vec<Option<WholeRow>>,
    sql: String,
) -> Result<ChangeSet, DriverError> {
    let kept = |names: &[String], wanted: &[StoredValue], now: &[StoredValue]| {
        wanted.len() == now.len()
            && names
                .iter()
                .zip(wanted.iter().zip(now))
                .all(|(name, (wanted, now))| reviewed.filled_in.contains(name) || wanted == now)
    };
    if keys.len() != reviewed.rows.len() || found.len() != keys.len() {
        return Err(not_as_reviewed());
    }
    let mut set = reviewed.clone();
    for (row, (key, now)) in set.rows.iter_mut().zip(keys.into_iter().zip(found)) {
        let now = now.ok_or_else(not_as_reviewed)?;
        let values = now.values.map_err(|unfit| cannot_write(unfit.0))?;
        let same = kept(&reviewed.key_columns, &row.key, &key)
            && kept(&reviewed.changed_columns, &row.after, &values)
            && (row.digest_after == RowDigest::open() || row.digest_after == now.print.digest);
        if !same {
            return Err(not_as_reviewed());
        }
        row.key = key;
        row.after = values;
        row.digest_after = now.print.digest;
        row.columns_after = now.print.columns;
    }
    set.filled_in = Vec::new();
    set.sql = sql;
    Ok(set)
}

/// Nothing is written unless every row is as it was reviewed.
pub(crate) fn all_before(rows: Vec<RowNow>) -> Result<(), NotApplied> {
    if rows.iter().all(|row| row.state == RowState::Before) {
        Ok(())
    } else {
        Err(NotApplied::Conflict(rows))
    }
}

/// Nothing is committed unless every row is as the change says.
pub(crate) fn all_after(rows: &[RowNow]) -> Result<(), NotApplied> {
    if rows.iter().all(|row| row.state == RowState::After) {
        Ok(())
    } else {
        Err(not_as_reviewed().into())
    }
}
