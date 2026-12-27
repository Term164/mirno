//! Whole rows, read by key, and what stands for them.

use super::{
    column::{Column, Misfit, bound},
    shape::{Chosen, Leading, Shape},
};
use crate::{
    ChangeSet, ChangedRow, RowNow, StoredValue,
    cells::{self, NotUtf8},
    change::{
        common::{Marks, Matched, RowLock, Standing, Unfit, keys_of, row_now},
        table::Referrer,
    },
    messages::{change as say, label},
    mysql::{
        engine,
        rows::{ask, opt_text, opt_uint},
    },
};
use mirno_contracts::Cell;
use mysql_async::{Conn, Error, Params, Row, Value};

/// One row as it is: the texts of the changed columns and a mark for each compared column.
struct Found {
    /// With whether the text is read back as the same value.
    texts: Vec<(Option<String>, bool)>,
    marks: Marks,
}

/// Reads rows of one table by key.
pub(in crate::mysql) struct RowReader<'a> {
    pub shape: &'a Shape,
    pub chosen: &'a Chosen,
    pub compared: &'a [String],
    pub bytes_max: usize,
    pub lock: RowLock,
}

impl RowReader<'_> {
    /// One entry for each key, in the same order. `None` for a key without a row, or with more
    /// than one.
    async fn read(
        &self,
        conn: &mut Conn,
        keys: &[&[StoredValue]],
    ) -> Result<Vec<Option<Found>>, Error> {
        let mut found = Vec::with_capacity(keys.len());
        for some in keys.chunks(engine::ROWS_PER_QUESTION) {
            let sql = self.shape.select_rows(
                self.chosen,
                self.compared,
                self.bytes_max,
                some.len(),
                self.lock,
            );
            let values: Vec<Value> = some.iter().flat_map(|key| key.iter().map(bound)).collect();
            let rows = ask(conn, &sql, Params::Positional(values)).await?;
            for at in 0..some.len() {
                let mut own = rows
                    .iter()
                    .filter(|row| opt_uint(row, 0) == Some(at as u64));
                found.push(match (own.next(), own.next()) {
                    (Some(row), None) => Some(self.take_apart(row)),
                    _ => None,
                });
            }
        }
        Ok(found)
    }

    fn take_apart(&self, row: &Row) -> Found {
        let chosen = self.shape.chosen(self.chosen).count();
        let texts = (0..chosen).map(|at| {
            let at = 1 + at * 2;
            (opt_text(row, at), opt_uint(row, at + 1) == Some(1))
        });
        Found {
            texts: texts.collect(),
            marks: Marks(
                (1 + chosen * 2..row.len())
                    .map(|at| opt_text(row, at))
                    .collect(),
            ),
        }
    }

    /// The rows with these keys as they are now, with old values that can be put back.
    pub(in crate::mysql) async fn standing(
        &self,
        conn: &mut Conn,
        keys: &[&[StoredValue]],
    ) -> Result<Vec<Option<Standing>>, Error> {
        let found = self.read(conn, keys).await?;
        Ok(found
            .into_iter()
            .map(|row| {
                row.map(|row| Standing {
                    before: self.old_values(&row),
                    marks: row.marks,
                })
            })
            .collect())
    }

    fn old_values(&self, row: &Found) -> Result<Vec<StoredValue>, Unfit> {
        self.shape
            .chosen(self.chosen)
            .zip(&row.texts)
            .map(|(column, (text, comes_back))| {
                let value = column.value(text.as_deref(), self.bytes_max);
                match value {
                    Ok(value) if *comes_back => Ok(value),
                    Err(Misfit::TooLong) => Err(Unfit(say::too_long(self.bytes_max))),
                    Ok(_) | Err(Misfit::NotTaken) => Err(Unfit(format!(
                        "A row has a value in {} that the server would not take back, so the change could not be reverted.",
                        label(&column.name)
                    ))),
                }
            })
            .collect()
    }

    /// How every row of `set` stands to it.
    pub(in crate::mysql) async fn compare(
        &self,
        conn: &mut Conn,
        set: &ChangeSet,
    ) -> Result<Vec<RowNow>, Error> {
        let keys: Vec<&[StoredValue]> = keys_of(set).collect();
        let found = self.read(conn, &keys).await?;
        Ok(set
            .rows
            .iter()
            .zip(found)
            .map(|(wanted, row)| {
                row_now(
                    wanted,
                    self.compared,
                    row.map(|row| (row.marks.print(), self.shown(&row))),
                )
            })
            .collect())
    }

    /// A value that cannot be part of a change is shown as the text that was read.
    fn shown(&self, row: &Found) -> Vec<Cell> {
        let show = |column: &Column, text: Option<&str>| match column.value(text, self.bytes_max) {
            Ok(value) => value.cell(),
            Err(_) => cells::text_cell(
                text.unwrap_or_default().as_bytes(),
                self.bytes_max,
                NotUtf8::Replace,
            ),
        };
        self.shape
            .chosen(self.chosen)
            .zip(&row.texts)
            .map(|(column, (text, _))| show(column, text.as_deref()))
            .collect()
    }
}

/// Whether a row of the table with the foreign key refers to `row`. With a held lock the answer is
/// about the rows as every other session left them, and it stays true.
pub(in crate::mysql) async fn refers(
    conn: &mut Conn,
    referrer: &Referrer,
    row: &ChangedRow,
    lock: RowLock,
) -> Result<bool, Error> {
    let sql = match lock {
        RowLock::Free => referrer.sql.clone(),
        RowLock::Held => format!("{} FOR SHARE", referrer.sql),
    };
    let key: Vec<Value> = row.key.iter().map(bound).collect();
    let rows = ask(conn, &sql, Params::Positional(key)).await?;
    Ok(!rows.is_empty())
}

/// Takes apart one row of [`Shape::matched_rows`], where the statement sets the first `asked` of
/// the chosen columns.
pub(in crate::mysql) fn read_matched(
    row: &Row,
    leading: Leading,
    shape: &Shape,
    chosen: &Chosen,
    asked: usize,
    bytes_max: usize,
) -> Result<Matched, Unfit> {
    let mut at = 0;
    let mut key = Vec::new();
    for column in shape.keys().filter(|_| leading == Leading::Key) {
        match column.value(opt_text(row, at).as_deref(), bytes_max) {
            Ok(value) if value != StoredValue::Null => key.push(value),
            _ => {
                return Err(Unfit(say::KEY_NOT_SHOWN.to_owned()));
            }
        }
        at += 1;
    }
    let (mut after, mut marks) = (Vec::new(), Vec::new());
    for (place, column) in shape.chosen(chosen).enumerate() {
        let shown = label(&column.name);
        let text = opt_text(row, at);
        if text.is_none() && place >= asked {
            return Err(Unfit(format!(
                "The table sets {shown} on its own, and the server did not say to what time."
            )));
        }
        if text.is_none() && !column.nullable {
            return Err(Unfit(say::BREAKS_NOT_NULL.to_owned()));
        }
        let taken = opt_uint(row, at + 2) == Some(1);
        match column.value(text.as_deref(), bytes_max) {
            Ok(value) if taken => after.push(value),
            Err(Misfit::TooLong) => return Err(Unfit(say::too_long(bytes_max))),
            Ok(_) | Err(Misfit::NotTaken) => {
                return Err(Unfit(format!("{shown} cannot hold a new value as it is.")));
            }
        }
        marks.push(opt_text(row, at + 1));
        at += 3;
    }
    Ok(Matched { key, after, marks })
}
