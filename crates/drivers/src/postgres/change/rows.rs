//! Whole rows, read by key, and what stands for them.

use super::{
    super::params::TextParam,
    shape::{Chosen, Shape},
};
use crate::{
    ChangeSet, RowDigest, RowNow, RowState, StoredValue,
    cells::{self, NotUtf8},
    change::hex,
};
use futures_util::future::try_join_all;
use mirno_contracts::{Cell, ColumnType};
use sha2::{Digest, Sha256};
use tokio_postgres::{GenericClient, Row, Statement, types::ToSql};

/// As the server takes it.
pub(super) fn bound(value: &StoredValue) -> TextParam {
    TextParam::new(match value {
        StoredValue::Null => None,
        StoredValue::Integer(v) => Some(v.to_string()),
        StoredValue::Real(bits) => Some(f64::from_bits(*bits).to_string()),
        StoredValue::Text(text) | StoredValue::Typed { text, .. } => Some(text.clone()),
    })
}

pub(super) fn references(values: &[TextParam]) -> Vec<&(dyn ToSql + Sync)> {
    values.iter().map(|value| value as _).collect()
}

/// `None` for a text that is too long to be shown to a person in full.
pub(super) fn stored(
    kind: ColumnType,
    text: Option<String>,
    bytes_max: usize,
) -> Option<StoredValue> {
    match text {
        None => Some(StoredValue::Null),
        Some(text) => (text.len() <= bytes_max).then_some(StoredValue::Typed { kind, text }),
    }
}

/// Stands for one value of a column. The server makes the same out of what it holds, so a value
/// that is not part of a change never has to be sent.
pub(super) fn mark_of(value: &StoredValue) -> Option<String> {
    match value {
        StoredValue::Null => None,
        StoredValue::Typed { text, .. } | StoredValue::Text(text) => {
            Some(hex(&Sha256::digest(text.as_bytes())))
        }
        StoredValue::Integer(v) => Some(hex(&Sha256::digest(v.to_string().as_bytes()))),
        StoredValue::Real(bits) => Some(hex(&Sha256::digest(
            f64::from_bits(*bits).to_string().as_bytes(),
        ))),
    }
}

/// One row as it is: the texts of the changed columns and a mark for each compared column.
pub(super) struct Found {
    texts: Vec<Option<String>>,
    marks: Vec<Option<String>>,
}

impl Found {
    fn read(row: &Row, chosen: usize) -> Result<Self, tokio_postgres::Error> {
        let all = (0..row.len())
            .map(|at| row.try_get::<_, Option<String>>(at))
            .collect::<Result<Vec<_>, _>>()?;
        let (texts, marks) = all.split_at(chosen);
        Ok(Self {
            texts: texts.to_vec(),
            marks: marks.to_vec(),
        })
    }

    /// `None` when one of them is too long to be shown in full.
    pub(super) fn values(
        &self,
        kinds: &[ColumnType],
        bytes_max: usize,
    ) -> Option<Vec<StoredValue>> {
        kinds
            .iter()
            .zip(&self.texts)
            .map(|(&kind, text)| stored(kind, text.clone(), bytes_max))
            .collect()
    }

    pub(super) fn digest(&self) -> RowDigest {
        digest(self.marks.iter().map(Option::as_deref))
    }

    /// The digest of this row with other values in some of its columns. `at` says where each of
    /// `values` stands among the marks.
    pub(super) fn digest_with(&self, at: &[usize], values: &[StoredValue]) -> RowDigest {
        let new: Vec<Option<String>> = values.iter().map(mark_of).collect();
        digest(self.marks.iter().enumerate().map(|(position, old)| {
            at.iter()
                .position(|&changed| changed == position)
                .map_or(old, |index| &new[index])
                .as_deref()
        }))
    }
}

/// A missing value and a mark never give the same bytes, because every mark has the same length.
fn digest<'a>(marks: impl Iterator<Item = Option<&'a str>>) -> RowDigest {
    let mut hash = Sha256::new();
    for mark in marks {
        hash.update(mark.unwrap_or("-"));
        hash.update([b'\n']);
    }
    RowDigest::finish(hash)
}

/// Reads rows of one table by key.
pub(super) struct RowReader<'a, C> {
    client: &'a C,
    statement: Statement,
    kinds: Vec<ColumnType>,
    bytes_max: usize,
}

impl<'a, C: GenericClient + Sync> RowReader<'a, C> {
    /// With `lock`, a row that was read stays as it is until the transaction ends.
    pub(super) async fn new(
        client: &'a C,
        shape: &Shape,
        chosen: &Chosen,
        compared: &[String],
        bytes_max: usize,
        lock: bool,
    ) -> Result<Self, tokio_postgres::Error> {
        let mut sql = shape.select_row(chosen, compared, bytes_max);
        if lock {
            sql.push_str(" FOR UPDATE");
        }
        Ok(Self {
            client,
            statement: client.prepare(&sql).await?,
            kinds: shape.chosen_kinds(chosen),
            bytes_max,
        })
    }

    /// One entry for each key, in the same order. The questions are sent together.
    pub(super) async fn read(
        &self,
        keys: impl Iterator<Item = &[StoredValue]>,
    ) -> Result<Vec<Option<Found>>, tokio_postgres::Error> {
        try_join_all(keys.map(|key| async move {
            let key: Vec<TextParam> = key.iter().map(bound).collect();
            self.client
                .query_opt(&self.statement, &references(&key))
                .await?
                .map(|row| Found::read(&row, self.kinds.len()))
                .transpose()
        }))
        .await
    }

    /// How every row of `set` stands to it.
    pub(super) async fn compare(
        &self,
        set: &ChangeSet,
    ) -> Result<Vec<RowNow>, tokio_postgres::Error> {
        let found = self
            .read(set.rows.iter().map(|row| row.key.as_slice()))
            .await?;
        Ok(set
            .rows
            .iter()
            .zip(found)
            .map(|(wanted, row)| {
                let Some(row) = row else {
                    return RowNow {
                        state: RowState::Other,
                        values: None,
                    };
                };
                let digest = row.digest();
                RowNow {
                    state: if digest == wanted.digest_before {
                        RowState::Before
                    } else if digest == wanted.digest_after {
                        RowState::After
                    } else {
                        RowState::Other
                    },
                    values: Some(self.shown(&row)),
                }
            })
            .collect())
    }

    /// A text that is too long is shown up to where it was read.
    fn shown(&self, row: &Found) -> Vec<Cell> {
        self.kinds
            .iter()
            .zip(&row.texts)
            .map(
                |(&kind, text)| match stored(kind, text.clone(), self.bytes_max) {
                    Some(value) => value.cell(),
                    None => cells::text_cell(
                        text.as_deref().unwrap_or_default().as_bytes(),
                        self.bytes_max,
                        NotUtf8::Replace,
                    ),
                },
            )
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(text: &str) -> StoredValue {
        StoredValue::Typed {
            kind: ColumnType::Text,
            text: text.to_owned(),
        }
    }

    fn row(values: &[StoredValue]) -> Found {
        Found {
            texts: Vec::new(),
            marks: values.iter().map(mark_of).collect(),
        }
    }

    #[test]
    fn rows_that_differ_in_a_missing_value_or_in_where_a_value_ends_have_other_digests() {
        let rows = [
            [StoredValue::Null, text("")],
            [text(""), StoredValue::Null],
            [text("-"), text("")],
            [text("ab"), text("c")],
            [text("a"), text("bc")],
        ];
        let digests: Vec<RowDigest> = rows.iter().map(|values| row(values).digest()).collect();
        for (at, one) in digests.iter().enumerate() {
            assert!(!digests[at + 1..].contains(one), "row {at}");
        }
    }

    #[test]
    fn a_digest_with_other_values_is_the_digest_of_the_changed_row() {
        let before = row(&[text("1"), StoredValue::Null, text("3")]);
        let after = row(&[text("9"), StoredValue::Null, StoredValue::Null]);
        assert_eq!(
            before.digest_with(&[2, 0], &[StoredValue::Null, text("9")]),
            after.digest()
        );
    }

    #[test]
    fn a_text_that_cannot_be_shown_in_full_is_no_value() {
        assert!(stored(ColumnType::Text, Some("abcd".to_owned()), 3).is_none());
        assert!(stored(ColumnType::Text, Some("abc".to_owned()), 3).is_some());
        assert_eq!(stored(ColumnType::Text, None, 3), Some(StoredValue::Null));
    }
}
