//! Whole rows, read by key, and what stands for them.

use super::shape::{Affinity, Shape};
use crate::{
    ChangeSet, ColumnMarks, RowDigest, RowNow, RowPrint, RowState, StoredValue,
    change::common::{replaced, row_now},
};
use mirno_contracts::{Cell, ColumnType};
use rusqlite::{
    Connection, Statement, params_from_iter,
    types::{Value, ValueRef},
};
use sha2::{Digest, Sha256};

/// As SQLite takes it.
pub(super) fn bound(value: &StoredValue) -> Value {
    match value {
        StoredValue::Null => Value::Null,
        StoredValue::Integer(v) => Value::Integer(*v),
        StoredValue::Real(bits) => Value::Real(f64::from_bits(*bits)),
        // No SQLite change holds the second kind; its text is what it stands for.
        StoredValue::Text(text) | StoredValue::Typed { text, .. } => Value::Text(text.clone()),
    }
}

/// `None` for a value that cannot be shown to a person in full.
pub(super) fn stored(value: &Value, text_max_bytes: usize) -> Option<StoredValue> {
    match value {
        Value::Null => Some(StoredValue::Null),
        Value::Integer(v) => Some(StoredValue::Integer(*v)),
        Value::Real(v) => Some(StoredValue::Real(v.to_bits())),
        Value::Text(text) if text.len() <= text_max_bytes => Some(StoredValue::Text(text.clone())),
        Value::Text(_) | Value::Blob(_) => None,
    }
}

/// Text that is not UTF-8 is kept as the bytes it is.
pub(super) fn owned(value: ValueRef<'_>) -> Value {
    match value {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(v) => Value::Integer(v),
        ValueRef::Real(v) => Value::Real(v),
        ValueRef::Blob(bytes) => Value::Blob(bytes.to_vec()),
        ValueRef::Text(bytes) => match std::str::from_utf8(bytes) {
            Ok(text) => Value::Text(text.to_owned()),
            Err(_) => Value::Blob(bytes.to_vec()),
        },
    }
}

/// Every column of one row, in the order of the table.
pub(super) struct Row(Vec<Value>);

impl Row {
    pub(super) fn picked(&self, positions: &[usize]) -> Vec<&Value> {
        positions
            .iter()
            .map(|&position| &self.0[position])
            .collect()
    }

    pub(super) fn print(&self) -> RowPrint {
        print(self.0.iter())
    }

    /// What stands for this row with other values in some of its columns.
    pub(super) fn print_with(&self, positions: &[usize], values: &[Value]) -> RowPrint {
        print(replaced(&self.0, positions, values))
    }
}

fn print<'a>(values: impl Iterator<Item = &'a Value> + Clone) -> RowPrint {
    let each: Vec<RowDigest> = values
        .clone()
        .map(|value| digest(std::iter::once(value)))
        .collect();
    RowPrint {
        digest: digest(values),
        columns: ColumnMarks::new(each.iter().map(|mark| mark.0.as_str())),
    }
}

/// Kinds and lengths go in as well, so no two different rows give the same bytes.
fn digest<'a>(values: impl Iterator<Item = &'a Value>) -> RowDigest {
    let mut hash = Sha256::new();
    let mut part = |kind: u8, bytes: &[u8]| {
        hash.update([kind]);
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(bytes);
    };
    for value in values {
        match value {
            Value::Null => part(0, &[]),
            Value::Integer(v) => part(1, &v.to_le_bytes()),
            Value::Real(v) => part(2, &v.to_bits().to_le_bytes()),
            Value::Text(text) => part(3, text.as_bytes()),
            Value::Blob(bytes) => part(4, bytes),
        }
    }
    RowDigest::finish(hash)
}

/// Reads rows of one table by key.
pub(super) struct RowReader<'db> {
    statement: Statement<'db>,
    /// Every column of the table.
    names: Vec<String>,
}

pub(super) enum Found {
    One(Row),
    Gone,
    /// The key is unique by another rule than the one rows are looked up with.
    Several,
}

impl<'db> RowReader<'db> {
    pub(super) fn new(db: &'db Connection, shape: &Shape) -> rusqlite::Result<Self> {
        Ok(Self {
            statement: db.prepare(&shape.select_row())?,
            names: shape.all_names(),
        })
    }

    pub(super) fn read(&mut self, key: &[StoredValue]) -> rusqlite::Result<Found> {
        let width = self.statement.column_count();
        let mut rows = self
            .statement
            .query(params_from_iter(key.iter().map(bound)))?;
        let Some(row) = rows.next()? else {
            return Ok(Found::Gone);
        };
        let mut values = Vec::with_capacity(width);
        for at in 0..width {
            values.push(owned(row.get_ref(at)?));
        }
        if rows.next()?.is_some() {
            return Ok(Found::Several);
        }
        Ok(Found::One(Row(values)))
    }

    /// How every row of `set` stands to it. `changed` are the positions of its changed columns.
    pub(super) fn compare(
        &mut self,
        set: &ChangeSet,
        changed: &[usize],
        text_max_bytes: usize,
    ) -> rusqlite::Result<Vec<RowNow>> {
        set.rows
            .iter()
            .map(|wanted| {
                let found = match self.read(&wanted.key)? {
                    Found::One(row) => {
                        let values = row
                            .picked(changed)
                            .into_iter()
                            .map(|value| shown(value, text_max_bytes))
                            .collect();
                        Some((row.print(), values))
                    }
                    Found::Gone => None,
                    Found::Several => {
                        return Ok(RowNow {
                            state: RowState::Other,
                            values: None,
                            changed: Vec::new(),
                        });
                    }
                };
                Ok(row_now(wanted, &self.names, found))
            })
            .collect()
    }
}

fn shown(value: &Value, text_max_bytes: usize) -> Cell {
    super::super::value::to_cell(value.into(), ColumnType::Unknown, text_max_bytes)
}

/// Turns new values into what the columns of the table would hold, by writing them into columns
/// of the same kind in memory. The kinds are Mirno's own words, never text of the file.
pub(super) struct Scratch {
    db: Connection,
    width: usize,
}

impl Scratch {
    pub(super) fn new(affinities: &[Affinity]) -> rusqlite::Result<Self> {
        let db = Connection::open_in_memory()?;
        let columns: Vec<String> = affinities
            .iter()
            .enumerate()
            .map(|(at, affinity)| format!("c{at} {}", affinity.declared()))
            .collect();
        db.execute_batch(&format!("CREATE TABLE scratch ({})", columns.join(", ")))?;
        Ok(Self {
            db,
            width: affinities.len(),
        })
    }

    pub(super) fn settle(&self, values: Vec<Value>) -> rusqlite::Result<Vec<Value>> {
        let holes: Vec<String> = (1..=self.width).map(|at| format!("?{at}")).collect();
        self.db.execute("DELETE FROM scratch", [])?;
        self.db.execute(
            &format!("INSERT INTO scratch VALUES ({})", holes.join(", ")),
            params_from_iter(values),
        )?;
        self.db.query_row("SELECT * FROM scratch", [], |row| {
            (0..self.width).map(|at| row.get(at)).collect()
        })
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;

    #[test]
    fn rows_that_differ_only_in_kind_or_in_where_a_value_ends_have_other_digests() {
        let text = |t: &str| Value::Text(t.to_owned());
        let rows = [
            vec![Value::Null, text("")],
            vec![text(""), Value::Null],
            vec![text("ab"), text("c")],
            vec![text("a"), text("bc")],
            vec![Value::Integer(1), text("c")],
            vec![Value::Real(1.0), text("c")],
            vec![text("1"), text("c")],
            vec![Value::Blob(b"ab".to_vec()), text("c")],
        ];
        let digests: Vec<RowDigest> = rows.iter().map(|row| digest(row.iter())).collect();
        for (at, one) in digests.iter().enumerate() {
            assert!(!digests[at + 1..].contains(one), "row {at}");
        }
    }

    #[test]
    fn a_digest_with_other_values_is_the_digest_of_the_changed_row() {
        let row = Row(vec![Value::Integer(1), Value::Null, Value::Integer(3)]);
        let changed = Row(vec![
            Value::Integer(9),
            Value::Null,
            Value::Text("x".to_owned()),
        ]);
        let new = [Value::Text("x".to_owned()), Value::Integer(9)];
        assert_eq!(row.print_with(&[2, 0], &new), changed.print());
    }

    /// Digests are kept with the way back of a change, so their bytes are fixed.
    #[test]
    fn digests_keep_their_bytes() {
        let row = Row(vec![
            Value::Null,
            Value::Integer(7),
            Value::Real(1.5),
            Value::Text("abc".to_owned()),
            Value::Blob(vec![0, 255]),
        ]);
        assert_eq!(
            row.print().digest.0,
            "f29af64789cafa12fbfadc6bb6f0e60ec9040e432d773f5203496f82f9d1827b"
        );
        let new = [Value::Text("x".to_owned()), Value::Integer(-1)];
        assert_eq!(
            row.print_with(&[3, 0], &new).digest.0,
            "ddcf7390bc5c05c9e546051a7482ca8d1b9b58bc797d2d18dc4e839425a6c22b"
        );
    }

    #[test]
    fn new_values_become_what_the_column_would_hold() {
        let scratch =
            Scratch::new(&[Affinity::Integer, Affinity::Text, Affinity::Real]).expect("scratch");
        let settled = scratch
            .settle(vec![
                Value::Text("12".to_owned()),
                Value::Integer(5),
                Value::Integer(2),
            ])
            .expect("settled");
        assert_eq!(
            settled,
            [
                Value::Integer(12),
                Value::Text("5".to_owned()),
                Value::Real(2.0)
            ]
        );
    }
}
