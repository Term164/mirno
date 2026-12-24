//! Finds out what a change means, and how rows stand to it later. Reads only.

use super::{
    super::{
        error::unexpected,
        run::{Env, Reads, checked, quote_ident},
    },
    rows::{RowReader, bound, mark_of, references, stored},
    shape::{Adding, Chosen, Referrer, Shape},
};
use crate::{
    ChangeRequest, ChangeSet, ChangedRow, Compared, DriverError, Resolved, StatementNames,
    StoredValue,
    change::common::{
        Facts, Matched, RowLock, Standing, Unfit, columns_not_told_apart, count_fits, deleted_row,
        new_row, picked, positions,
    },
    messages::change as say,
};
use mirno_contracts::{ChangeAction, ColumnType, Dialect, ErrorCode};
use mirno_policy::{ChangeStatement, StatedChange};
use tokio_postgres::{Client, GenericClient, Row, Transaction};

/// The names in the conditions and new values of a change, which are text of a caller.
///
/// # Errors
/// Fails when the SQL check does not let them through as a read.
pub(in crate::postgres) fn names_in(
    statement: &ChangeStatement,
) -> Result<StatementNames, DriverError> {
    mirno_policy::classify_read(Dialect::Postgres, &statement.values_query(&[]))
        .map(|read| StatementNames {
            all: read.names.all,
            after_dot: read.names.after_dot,
        })
        .map_err(|error| DriverError::new(error.code, error.message))
}

/// The table and the columns a change is about, once both are known to fit.
struct Subject {
    shape: Shape,
    /// The columns that the statement gives values to.
    chosen: Chosen,
    /// See [`crate::ChangeSet::filled_in`].
    filled_in: Vec<String>,
}

impl Subject {
    async fn load(
        env: &Env<'_>,
        tx: &Transaction<'_>,
        statement: &ChangeStatement,
    ) -> Result<Result<Self, Unfit>, DriverError> {
        let loaded = env
            .sup
            .run(Shape::load(tx, &statement.table, env.schema))
            .await?;
        let shape = match loaded {
            Ok(shape) => shape,
            Err(unfit) => return Ok(Err(unfit)),
        };
        let names = statement.columns();
        let filled_in = match statement.action() {
            ChangeAction::Update => {
                let chosen = match env.sup.run(shape.changeable(tx, &names)).await? {
                    Ok(chosen) => chosen,
                    Err(unfit) => return Ok(Err(unfit)),
                };
                return Ok(match shape.unreadable(&chosen) {
                    Some(column) => Err(Unfit(say::hidden_from_reader(&column))),
                    None => Ok(Self {
                        shape,
                        chosen,
                        filled_in: Vec::new(),
                    }),
                });
            }
            ChangeAction::Insert => shape.rest().and_then(|_| shape.adding(&names)),
            ChangeAction::Delete => shape.rest().map(|_| Adding {
                given: Chosen::default(),
                filled_in: Vec::new(),
            }),
        };
        Ok(filled_in.map(|Adding { given, filled_in }| Self {
            shape,
            chosen: given,
            filled_in,
        }))
    }

    /// How many columns stand before the new values, and what they hold: the key of a row, or the
    /// place of a new one.
    fn leading(&self, action: ChangeAction) -> Vec<ColumnType> {
        if action == ChangeAction::Insert {
            vec![ColumnType::Int]
        } else {
            self.shape.key_kinds()
        }
    }

    /// The change as the caller meant it. A delete gives no value whose type could be wrong.
    fn as_meant(&self, statement: &ChangeStatement) -> Option<String> {
        match &statement.change {
            StatedChange::Update {
                assignments,
                condition,
            } => {
                let values: Vec<String> = assignments
                    .iter()
                    .map(|(column, value)| format!("{} = ({value})", quote_ident(column)))
                    .collect();
                Some(format!(
                    "UPDATE {} SET {} WHERE ({})",
                    statement.source,
                    values.join(", "),
                    condition.as_deref().unwrap_or("true")
                ))
            }
            StatedChange::Insert { columns, rows } => {
                let columns: Vec<String> = columns.iter().map(|name| quote_ident(name)).collect();
                let rows: Vec<String> = rows
                    .iter()
                    .map(|row| {
                        let values: Vec<String> =
                            row.iter().map(|value| format!("({value})")).collect();
                        format!("({})", values.join(", "))
                    })
                    .collect();
                Some(format!(
                    "INSERT INTO {} ({}){} VALUES {}",
                    statement.source,
                    columns.join(", "),
                    self.shape.overriding(&self.chosen),
                    rows.join(", ")
                ))
            }
            StatedChange::Delete { .. } => None,
        }
    }
}

pub(in crate::postgres) async fn resolve(
    env: &Env<'_>,
    client: &mut Client,
    request: &ChangeRequest,
) -> Result<Resolved, DriverError> {
    // In a transaction of its own, so that its locks are not taken for those of the caller's text.
    let first = {
        let tx = env.open(client, Reads::Latest).await?;
        match Subject::load(env, &tx, &request.statement).await? {
            Ok(subject) => {
                // Read by the server and never run. It refuses a value whose type the column does
                // not take, where the casts of the query below would turn it into one.
                if let Some(sql) = subject.as_meant(&request.statement) {
                    env.sup.run(tx.prepare(&sql)).await?;
                }
                subject
            }
            Err(unfit) => return Ok(unfit.into()),
        }
    };
    let keys: Vec<String> = first
        .shape
        .key_names()
        .iter()
        .map(|name| quote_ident(name))
        .collect();
    // One row more than allowed is read, to know that there are too many.
    let action = request.statement.action();
    let sql = first.shape.matched_rows(
        first.leading(action).len(),
        &first.chosen,
        &request.statement.values_query(&keys),
        u64::from(request.rows_max) + 1,
        request.value_max_bytes,
    );
    // Everything after this comes from the state of the database that these rows are of.
    checked(
        env,
        client,
        Reads::Snapshot,
        &sql,
        &[],
        async |tx, statement, _| {
            let rows = env.sup.run(tx.query(statement, &[])).await?;
            env.confirm_scope().await?;
            let subject = match Subject::load(env, tx, &request.statement).await? {
                Ok(subject) if subject.shape.definition == first.shape.definition => subject,
                _ => {
                    return Err(DriverError::new(
                        ErrorCode::Conflict,
                        say::ALTERED_WHILE_READ,
                    ));
                }
            };
            settle(env, tx, &rows, subject, request).await
        },
    )
    .await
}

/// Reads the matched rows as they are and puts the change together.
async fn settle(
    env: &Env<'_>,
    tx: &Transaction<'_>,
    rows: &[Row],
    subject: Subject,
    request: &ChangeRequest,
) -> Result<Resolved, DriverError> {
    let action = request.statement.action();
    let leading = subject.leading(action);
    let Subject {
        shape,
        chosen,
        filled_in,
    } = subject;
    if let Err(unfit) = count_fits(rows.len(), request.rows_max) {
        return Ok(unfit.into());
    }
    let bytes_max = request.value_max_bytes;
    let mut matched = Vec::with_capacity(rows.len());
    for row in rows {
        match read_matched(row, &leading, &shape, &chosen, bytes_max)? {
            Ok(row) => matched.push(row),
            Err(unfit) => return Ok(unfit.into()),
        }
    }
    let at_rows = Rows {
        env,
        tx,
        bytes_max,
        matched,
    };
    match action {
        ChangeAction::Update => {}
        ChangeAction::Insert => return at_rows.insert(shape, &chosen, filled_in).await,
        ChangeAction::Delete => return at_rows.delete(shape).await,
    }
    let Rows { matched, .. } = at_rows;
    let compared = shape.readable_names();
    let changed_columns = shape.chosen_names(&chosen);
    let at = positions(&changed_columns, &compared).ok_or_else(columns_not_told_apart)?;
    let reader = env
        .sup
        .run(RowReader::new(
            tx,
            &shape,
            &chosen,
            &compared,
            bytes_max,
            RowLock::Free,
        ))
        .await?;
    let found = env
        .sup
        .run(reader.read(matched.iter().map(|row| row.key.as_slice())))
        .await?;
    let kinds = shape.chosen_kinds(&chosen);
    let found = found
        .into_iter()
        .map(|row| row.map(|row| row.standing(&kinds, bytes_max)))
        .collect();
    let facts = Facts {
        action,
        filled_in,
        inverse_sql: None,
        sql: shape.update_row(&chosen),
        key_columns: shape.key_names(),
        changed_columns,
        definition: shape.definition,
        table: shape.table,
        compared_columns: compared,
    };
    Ok(facts.settle(matched, found, &at, at.len(), Vec::new()))
}

/// The rows of a change that adds or deletes some.
struct Rows<'a> {
    env: &'a Env<'a>,
    tx: &'a Transaction<'a>,
    bytes_max: usize,
    /// For a new row the key is its place among the new ones.
    matched: Vec<Matched>,
}

impl Rows<'_> {
    async fn standing(
        &self,
        shape: &Shape,
        rest: &Chosen,
        keys: impl Iterator<Item = &[StoredValue]>,
    ) -> Result<Vec<Option<Standing>>, DriverError> {
        let compared = shape.readable_names();
        let reader = RowReader::new(
            self.tx,
            shape,
            rest,
            &compared,
            self.bytes_max,
            RowLock::Free,
        );
        let reader = self.env.sup.run(reader).await?;
        let kinds = shape.chosen_kinds(rest);
        Ok(self
            .env
            .sup
            .run(reader.read(keys))
            .await?
            .into_iter()
            .map(|row| row.map(|row| row.standing(&kinds, self.bytes_max)))
            .collect())
    }

    /// Rows that go are kept whole, and nothing may go or change along with them.
    async fn delete(self, shape: Shape) -> Result<Resolved, DriverError> {
        let rest = match shape.rest() {
            Ok(rest) => rest,
            Err(unfit) => return Ok(unfit.into()),
        };
        let keys = self.matched.iter().map(|row| row.key.as_slice());
        let found = self.standing(&shape, &rest, keys).await?;
        let mut rows = Vec::with_capacity(found.len());
        for (row, found) in self.matched.iter().zip(found) {
            let Some(found) = found else {
                return Ok(Resolved::refused(say::KEY_NOT_ONE_ROW));
            };
            match found.before {
                Ok(before) => {
                    rows.push(deleted_row(row.key.clone(), before, found.marks.print()));
                }
                Err(_) => return Ok(Resolved::refused(say::not_put_back(self.bytes_max))),
            }
        }
        let referrers = match self.env.sup.run(shape.referrers(self.tx)).await? {
            Ok(referrers) => referrers,
            Err(unfit) => return Ok(unfit.into()),
        };
        // Rows of the same table can go in the same change, children first. The writer sees that.
        for referrer in referrers.iter().filter(|referrer| !referrer.own) {
            for row in &rows {
                if self.env.sup.run(refers(self.tx, referrer, row)).await? {
                    return Ok(Resolved::refused(say::rows_refer(&referrer.table)));
                }
            }
        }
        let facts = Facts {
            action: ChangeAction::Delete,
            sql: shape.delete_row(),
            inverse_sql: Some(shape.insert_row(&[])),
            key_columns: shape.key_names(),
            changed_columns: shape.chosen_names(&rest),
            filled_in: Vec::new(),
            compared_columns: shape.readable_names(),
            definition: shape.definition,
            table: shape.table,
        };
        Ok(facts.resolve(rows, 0, Vec::new()))
    }

    async fn insert(
        self,
        shape: Shape,
        given: &Chosen,
        filled_in: Vec<String>,
    ) -> Result<Resolved, DriverError> {
        let rest = match shape.rest() {
            Ok(rest) => rest,
            Err(unfit) => return Ok(unfit.into()),
        };
        let names = shape.chosen_names(given);
        let (keys, others) = (shape.key_names(), shape.chosen_names(&rest));
        let mut rows = Vec::with_capacity(self.matched.len());
        for Matched { after, .. } in &self.matched {
            let empty = after
                .iter()
                .enumerate()
                .any(|(at, value)| *value == StoredValue::Null && shape.needs_value(given, at));
            if empty {
                return Ok(Resolved::refused(say::BREAKS_NOT_NULL));
            }
            rows.push(new_row(
                picked(&keys, &names, after),
                picked(&others, &names, after),
            ));
        }
        if !keys.iter().any(|key| filled_in.contains(key)) {
            let keys = rows.iter().map(|row| row.key.as_slice());
            let found = self.standing(&shape, &rest, keys).await?;
            if found.iter().any(Option::is_some) {
                return Ok(Resolved::refused(say::KEY_TAKEN));
            }
        }
        let facts = Facts {
            action: ChangeAction::Insert,
            sql: shape.insert_row(&filled_in),
            inverse_sql: Some(shape.delete_row()),
            key_columns: keys,
            changed_columns: others,
            filled_in,
            compared_columns: shape.readable_names(),
            definition: shape.definition,
            table: shape.table,
        };
        Ok(facts.resolve(rows, 0, Vec::new()))
    }
}

/// Whether a row of the table with the foreign key refers to `row`.
pub(super) async fn refers(
    client: &(impl GenericClient + Sync),
    referrer: &Referrer,
    row: &ChangedRow,
) -> Result<bool, tokio_postgres::Error> {
    let key: Vec<_> = row.key.iter().map(bound).collect();
    client
        .query_one(referrer.sql.as_str(), &references(&key))
        .await?
        .try_get(0)
}

/// Takes apart one row of [`Shape::matched_rows`].
fn read_matched(
    row: &Row,
    key_kinds: &[ColumnType],
    shape: &Shape,
    chosen: &Chosen,
    bytes_max: usize,
) -> Result<Result<Matched, Unfit>, DriverError> {
    let kinds = shape.chosen_kinds(chosen);
    let text = |at: usize| {
        row.try_get::<_, Option<String>>(at)
            .map_err(|_| unexpected())
    };
    let mut key = Vec::with_capacity(key_kinds.len());
    for (at, kind) in key_kinds.iter().enumerate() {
        match stored(*kind, text(at)?, bytes_max) {
            Some(value) if value != StoredValue::Null => key.push(value),
            _ => {
                return Ok(Err(Unfit(say::KEY_NOT_SHOWN.to_owned())));
            }
        }
    }
    let mut after = Vec::with_capacity(kinds.len());
    for (index, (kind, name)) in kinds.iter().zip(shape.chosen_names(chosen)).enumerate() {
        let at = key_kinds.len() + index * 2;
        let cut_off: bool = row.try_get(at + 1).map_err(|_| unexpected())?;
        if cut_off {
            return Ok(Err(Unfit(format!(
                "A new value is longer than {} allows.",
                super::super::error::label(&name)
            ))));
        }
        match stored(*kind, text(at)?, bytes_max) {
            Some(value) => after.push(value),
            None => return Ok(Err(Unfit(say::too_long(bytes_max)))),
        }
    }
    let marks = after.iter().map(mark_of).collect();
    Ok(Ok(Matched { key, after, marks }))
}

/// Says how the rows of a change are now.
pub(in crate::postgres) async fn compare(
    env: &Env<'_>,
    client: &mut Client,
    set: &ChangeSet,
    bytes_max: usize,
) -> Result<Compared, DriverError> {
    let tx = env.open(client, Reads::Snapshot).await?;
    let Ok(shape) = env
        .sup
        .run(Shape::load(&tx, &set.table, env.schema))
        .await?
    else {
        return Ok(Compared::TableChanged);
    };
    if shape.definition != set.definition {
        return Ok(Compared::TableChanged);
    }
    let Some(chosen) = env.sup.run(shape.columns_of(&tx, set)).await? else {
        return Ok(Compared::TableChanged);
    };
    let reader = env
        .sup
        .run(RowReader::new(
            &tx,
            &shape,
            &chosen,
            &set.compared_columns,
            bytes_max,
            RowLock::Free,
        ))
        .await?;
    env.sup.run(reader.compare(set)).await.map(Compared::Rows)
}
