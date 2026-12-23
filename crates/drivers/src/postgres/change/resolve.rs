//! Finds out what a change means, and how rows stand to it later. Reads only.

use super::{
    super::{
        error::unexpected,
        run::{Env, checked, quote_ident},
    },
    rows::{RowReader, stored},
    shape::{Chosen, Shape, Unfit},
};
use crate::{
    ChangeRequest, ChangeSet, ChangedRow, Compared, DriverError, Resolved, StatementNames,
    StoredValue,
};
use mirno_contracts::{Dialect, ErrorCode};
use mirno_policy::ChangeStatement;
use tokio_postgres::{Client, Row, Transaction};

fn refused(reason: impl Into<String>) -> Result<Resolved, DriverError> {
    Ok(Resolved::Refused {
        reason: reason.into(),
    })
}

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

/// The key of a row that a change matches, with its new values as the columns would hold them.
struct Matched {
    key: Vec<StoredValue>,
    after: Vec<StoredValue>,
}

/// The table and the columns a change is about, once both are known to fit.
struct Subject {
    shape: Shape,
    chosen: Chosen,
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
        let names: Vec<String> = statement
            .assignments
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        Ok(match env.sup.run(shape.changeable(tx, &names)).await? {
            Ok(chosen) => match shape.unreadable(&chosen) {
                Some(column) => Err(Unfit(format!(
                    "The account that reads may not see {column}, so a change of it cannot be reviewed."
                ))),
                None => Ok(Self { shape, chosen }),
            },
            Err(unfit) => Err(unfit),
        })
    }
}

/// The change as the caller meant it.
fn as_update(statement: &ChangeStatement) -> String {
    let values: Vec<String> = statement
        .assignments
        .iter()
        .map(|(column, value)| format!("{} = ({value})", quote_ident(column)))
        .collect();
    let condition = statement.condition.as_deref().unwrap_or("true");
    format!(
        "UPDATE {} SET {} WHERE ({condition})",
        statement.source,
        values.join(", ")
    )
}

pub(in crate::postgres) async fn resolve(
    env: &Env<'_>,
    client: &mut Client,
    request: &ChangeRequest,
) -> Result<Resolved, DriverError> {
    // In a transaction of its own, so that its locks are not taken for those of the caller's text.
    let first = {
        let tx = env.open(client, false).await?;
        match Subject::load(env, &tx, &request.statement).await? {
            Ok(subject) => {
                // Read by the server and never run. It refuses a value whose type the column does
                // not take, where the casts of the query below would turn it into one.
                env.sup
                    .run(tx.prepare(&as_update(&request.statement)))
                    .await?;
                subject
            }
            Err(Unfit(reason)) => return refused(reason),
        }
    };
    let keys: Vec<String> = first
        .shape
        .key_names()
        .iter()
        .map(|name| quote_ident(name))
        .collect();
    // One row more than allowed is read, to know that there are too many.
    let sql = first.shape.matched_rows(
        &first.chosen,
        &request.statement.values_query(&keys),
        u64::from(request.rows_max) + 1,
        request.value_max_bytes,
    );
    // Everything after this comes from the state of the database that these rows are of.
    checked(env, client, true, &sql, &[], async |tx, statement, _| {
        let rows = env.sup.run(tx.query(statement, &[])).await?;
        env.confirm_scope().await?;
        let subject = match Subject::load(env, tx, &request.statement).await? {
            Ok(subject) if subject.shape.definition == first.shape.definition => subject,
            _ => {
                return Err(DriverError::new(
                    ErrorCode::Conflict,
                    "The table was altered while Mirno read it. Try again.",
                ));
            }
        };
        settle(env, tx, &rows, subject, request).await
    })
    .await
}

/// Reads the matched rows as they are and puts the change together.
async fn settle(
    env: &Env<'_>,
    tx: &Transaction<'_>,
    rows: &[Row],
    Subject { shape, chosen }: Subject,
    request: &ChangeRequest,
) -> Result<Resolved, DriverError> {
    if rows.is_empty() {
        return refused("No row matches, so there is nothing to change.");
    }
    if rows.len() > request.rows_max as usize {
        return refused(format!(
            "This would change more than {} rows, which is the most one change may.",
            request.rows_max
        ));
    }
    let bytes_max = request.value_max_bytes;
    let mut matched = Vec::with_capacity(rows.len());
    for row in rows {
        match read_matched(row, &shape, &chosen, bytes_max)? {
            Ok(row) => matched.push(row),
            Err(Unfit(reason)) => return refused(reason),
        }
    }
    let compared = shape.readable_names();
    let changed_columns = shape.chosen_names(&chosen);
    let at: Vec<usize> = changed_columns
        .iter()
        .map(|name| compared.iter().position(|other| other == name))
        .collect::<Option<_>>()
        .ok_or_else(unexpected)?;
    let reader = env
        .sup
        .run(RowReader::new(
            tx, &shape, &chosen, &compared, bytes_max, false,
        ))
        .await?;
    let found = env
        .sup
        .run(reader.read(matched.iter().map(|row| row.key.as_slice())))
        .await?;
    let kinds = shape.chosen_kinds(&chosen);
    let mut changed = Vec::with_capacity(matched.len());
    let mut unchanged = 0;
    for (Matched { key, after }, row) in matched.into_iter().zip(found) {
        let Some(row) = row else {
            return refused("A key does not name a row, so the rows cannot be told apart.");
        };
        let (digest_before, digest_after) = (row.digest(), row.digest_with(&at, &after));
        if digest_before == digest_after {
            unchanged += 1;
            continue;
        }
        let Some(before) = row.values(&kinds, bytes_max) else {
            return refused(too_long(bytes_max));
        };
        changed.push(ChangedRow {
            key,
            before,
            after,
            digest_before,
            digest_after,
        });
    }
    if changed.is_empty() {
        return refused("Every row that matches has these values already.");
    }
    Ok(Resolved::Ready {
        set: ChangeSet {
            sql: shape.update_row(&chosen),
            key_columns: shape.key_names(),
            changed_columns,
            definition: shape.definition,
            table: shape.table,
            rows: changed,
            compared_columns: compared,
        },
        unchanged,
    })
}

fn too_long(bytes_max: usize) -> String {
    format!(
        "A value that would change is longer than {bytes_max} bytes, so it cannot be shown in full."
    )
}

/// Takes apart one row of [`Shape::matched_rows`].
fn read_matched(
    row: &Row,
    shape: &Shape,
    chosen: &Chosen,
    bytes_max: usize,
) -> Result<Result<Matched, Unfit>, DriverError> {
    let (key_kinds, kinds) = (shape.key_kinds(), shape.chosen_kinds(chosen));
    let text = |at: usize| {
        row.try_get::<_, Option<String>>(at)
            .map_err(|_| unexpected())
    };
    let mut key = Vec::with_capacity(key_kinds.len());
    for (at, kind) in key_kinds.iter().enumerate() {
        match stored(*kind, text(at)?, bytes_max) {
            Some(value) if value != StoredValue::Null => key.push(value),
            _ => {
                return Ok(Err(Unfit(
                    "A row has a key that is too long to be shown in full.".to_owned(),
                )));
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
            None => return Ok(Err(Unfit(too_long(bytes_max)))),
        }
    }
    Ok(Ok(Matched { key, after }))
}

/// Says how the rows of a change are now.
pub(in crate::postgres) async fn compare(
    env: &Env<'_>,
    client: &mut Client,
    set: &ChangeSet,
    bytes_max: usize,
) -> Result<Compared, DriverError> {
    let tx = env.open(client, true).await?;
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
    let Ok(chosen) = env
        .sup
        .run(shape.changeable(&tx, &set.changed_columns))
        .await?
    else {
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
            false,
        ))
        .await?;
    env.sup.run(reader.compare(set)).await.map(Compared::Rows)
}
