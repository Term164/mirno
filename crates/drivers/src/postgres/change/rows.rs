//! Whole rows, read by key, and what stands for them.

use super::{
    super::params::TextParam,
    shape::{Chosen, Shape},
};
use crate::{
    ChangeSet, RowNow, StoredValue,
    cells::{self, NotUtf8},
    change::{
        common::{Mark, Marks, RowLock, Standing, Unfit, keys_of, row_now},
        hex,
    },
    messages::change as say,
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
pub(super) fn mark_of(value: &StoredValue) -> Mark {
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
    marks: Marks,
}

impl Found {
    fn read(row: &Row, chosen: usize) -> Result<Self, tokio_postgres::Error> {
        let all = (0..row.len())
            .map(|at| row.try_get::<_, Option<String>>(at))
            .collect::<Result<Vec<_>, _>>()?;
        let (texts, marks) = all.split_at(chosen);
        Ok(Self {
            texts: texts.to_vec(),
            marks: Marks(marks.to_vec()),
        })
    }

    pub(super) fn standing(self, kinds: &[ColumnType], bytes_max: usize) -> Standing {
        let before: Option<Vec<StoredValue>> = kinds
            .iter()
            .zip(self.texts)
            .map(|(&kind, text)| stored(kind, text, bytes_max))
            .collect();
        Standing {
            before: before.ok_or_else(|| Unfit(say::too_long(bytes_max))),
            marks: self.marks,
        }
    }
}

/// Reads rows of one table by key.
pub(super) struct RowReader<'a, C> {
    client: &'a C,
    statement: Statement,
    compared: Vec<String>,
    kinds: Vec<ColumnType>,
    bytes_max: usize,
}

impl<'a, C: GenericClient + Sync> RowReader<'a, C> {
    pub(super) async fn new(
        client: &'a C,
        shape: &Shape,
        chosen: &Chosen,
        compared: &[String],
        bytes_max: usize,
        lock: RowLock,
    ) -> Result<Self, tokio_postgres::Error> {
        let mut sql = shape.select_row(chosen, compared, bytes_max);
        if lock == RowLock::Held {
            sql.push_str(" FOR UPDATE");
        }
        Ok(Self {
            client,
            statement: client.prepare(&sql).await?,
            compared: compared.to_vec(),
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
        let found = self.read(keys_of(set)).await?;
        Ok(set
            .rows
            .iter()
            .zip(found)
            .map(|(wanted, row)| {
                row_now(
                    wanted,
                    &self.compared,
                    row.map(|row| (row.marks.print(), self.shown(&row))),
                )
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

    #[test]
    fn a_mark_is_the_sha256_of_the_text_the_server_writes() {
        let marks = [
            StoredValue::Null,
            StoredValue::Text("abc".to_owned()),
            StoredValue::Integer(42),
            StoredValue::Real(1.5f64.to_bits()),
            StoredValue::Typed {
                kind: ColumnType::Uuid,
                text: "abc".to_owned(),
            },
        ];
        let marks: Vec<Mark> = marks.iter().map(mark_of).collect();
        assert_eq!(
            marks,
            [
                None,
                Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_owned()),
                Some("73475cb40a568e8da8a045ced110137e159f890ac4da883b6b17dc651b3a8049".to_owned()),
                Some("9f29a130438b81170b92a42650f9a94291ecad60bd47af2a3886e75f7f728725".to_owned()),
                Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".to_owned())
            ]
        );
    }

    #[test]
    fn a_text_that_cannot_be_shown_in_full_is_no_value() {
        assert!(stored(ColumnType::Text, Some("abcd".to_owned()), 3).is_none());
        assert!(stored(ColumnType::Text, Some("abc".to_owned()), 3).is_some());
        assert_eq!(stored(ColumnType::Text, None, 3), Some(StoredValue::Null));
    }
}
