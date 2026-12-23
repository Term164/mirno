//! Finds out what a change means, and how rows stand to it later. Reads only.

use super::super::{
    guard::{self, Mode},
    scope::ActiveScope,
    worker::Ctx,
};
use super::{
    quoted,
    rows::{Found, RowReader, Scratch, owned, stored},
    shape::{Shape, Unfit},
};
use crate::{ChangeRequest, ChangeSet, ChangedRow, Compared, DriverError, Resolved, StoredValue};
use mirno_contracts::ErrorCode;
use rusqlite::{Connection, types::Value};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

fn refused(reason: impl Into<String>) -> Result<Resolved, DriverError> {
    Ok(Resolved::Refused {
        reason: reason.into(),
    })
}

/// The keys of the rows a change matches, with the new values before the columns settle them.
struct Matched {
    key: Vec<Value>,
    values: Vec<Value>,
}

impl Ctx {
    pub(in crate::sqlite) fn resolve_change(
        &self,
        db: &mut Connection,
        id: u64,
        request: &ChangeRequest,
    ) -> Result<Resolved, DriverError> {
        let deadline = Instant::now() + request.timeout;
        self.in_read_transaction(db, id, deadline, |db| self.resolve(db, request, deadline))
    }

    pub(in crate::sqlite) fn compare_change(
        &self,
        db: &mut Connection,
        id: u64,
        set: &ChangeSet,
        value_max_bytes: usize,
        timeout: Duration,
    ) -> Result<Compared, DriverError> {
        self.in_read_transaction(db, id, Instant::now() + timeout, |db| {
            let engine = |error: rusqlite::Error| self.map_error(&error);
            let Ok(shape) = Shape::load(db, &set.table).map_err(engine)? else {
                return Ok(Compared::TableChanged);
            };
            if shape.definition != set.definition {
                return Ok(Compared::TableChanged);
            }
            let Ok(changed) = shape.changeable(db, &set.changed_columns).map_err(engine)? else {
                return Ok(Compared::TableChanged);
            };
            RowReader::new(db, &shape)
                .and_then(|mut rows| rows.compare(set, changed.positions(), value_max_bytes))
                .map(Compared::Rows)
                .map_err(engine)
        })
    }

    /// Everything is read from one state of the file.
    fn in_read_transaction<T>(
        &self,
        db: &mut Connection,
        id: u64,
        deadline: Instant,
        work: impl FnOnce(&Connection) -> Result<T, DriverError>,
    ) -> Result<T, DriverError> {
        let outcome = self.supervised(db, id, deadline, None, None, |db| {
            db.execute_batch("BEGIN")
                .map_err(|error| self.map_error(&error))?;
            work(db)
        });
        // Outside the watch of the deadline, so the transaction always ends.
        if !db.is_autocommit() {
            let ended = db.execute_batch("ROLLBACK");
            if ended.is_err() || !db.is_autocommit() {
                return Err(DriverError::new(
                    ErrorCode::Internal,
                    "The database connection could not finish reading.",
                )
                .session_lost());
            }
        }
        outcome
    }

    fn resolve(
        &self,
        db: &Connection,
        request: &ChangeRequest,
        deadline: Instant,
    ) -> Result<Resolved, DriverError> {
        let engine = |error: rusqlite::Error| self.map_error(&error);
        let statement = &request.statement;
        let shape = match Shape::load(db, &statement.table).map_err(engine)? {
            Ok(shape) => shape,
            Err(Unfit(reason)) => return refused(reason),
        };
        let names: Vec<String> = statement
            .assignments
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        let changed = match shape.changeable(db, &names).map_err(engine)? {
            Ok(changed) => changed,
            Err(Unfit(reason)) => return refused(reason),
        };
        let matched = self.matched_rows(db, request, &shape.key_names(), deadline)?;
        if matched.is_empty() {
            return refused("No row matches, so there is nothing to change.");
        }
        if matched.len() > request.rows_max as usize {
            return refused(format!(
                "This would change more than {} rows, which is the most one change may.",
                request.rows_max
            ));
        }
        let scratch = Scratch::new(&shape.affinities(&changed)).map_err(engine)?;
        let mut reader = RowReader::new(db, &shape).map_err(engine)?;
        let show = |values: &[&Value]| -> Option<Vec<StoredValue>> {
            values
                .iter()
                .map(|value| stored(value, request.value_max_bytes))
                .collect()
        };
        let mut rows: Vec<ChangedRow> = Vec::with_capacity(matched.len());
        let mut unchanged = 0;
        for Matched { key, values } in matched {
            let Some(key) =
                show(&key.iter().collect::<Vec<_>>()).filter(|key| key.iter().all(identifies))
            else {
                return refused(
                    "A row has a key that is missing, binary or not a whole number or text, so it cannot be named for certain.",
                );
            };
            let Found::One(row) = reader.read(&key).map_err(engine)? else {
                return refused(
                    "A key does not name exactly one row, so the rows cannot be told apart.",
                );
            };
            let values = scratch.settle(values).map_err(engine)?;
            let before = row.picked(changed.positions());
            let after: Vec<&Value> = values.iter().collect();
            let (digest_before, digest_after) =
                (row.digest(), row.digest_with(changed.positions(), &values));
            if digest_before == digest_after {
                unchanged += 1;
                continue;
            }
            let (Some(before), Some(after)) = (show(&before), show(&after)) else {
                return refused(format!(
                    "A value that would change is binary or longer than {} bytes, so it cannot be shown in full.",
                    request.value_max_bytes
                ));
            };
            rows.push(ChangedRow {
                key,
                before,
                after,
                digest_before,
                digest_after,
            });
        }
        if rows.is_empty() {
            return refused("Every row that matches has these values already.");
        }
        Ok(Resolved::Ready {
            set: ChangeSet {
                sql: shape.update_row(&changed),
                key_columns: shape.key_names(),
                changed_columns: shape.chosen_names(&changed),
                definition: shape.definition.clone(),
                table: shape.table,
                rows,
                compared_columns: Vec::new(),
            },
            unchanged,
        })
    }

    /// Runs the conditions and new values of the change, which are text of a caller, under the
    /// same rules as any query of theirs. One row more than allowed is read, to know that there
    /// are too many.
    fn matched_rows(
        &self,
        db: &Connection,
        request: &ChangeRequest,
        keys: &[String],
        deadline: Instant,
    ) -> Result<Vec<Matched>, DriverError> {
        let leading: Vec<String> = keys.iter().map(|name| quoted(name)).collect();
        let order: Vec<String> = (1..=keys.len()).map(|at| at.to_string()).collect();
        let sql = format!(
            "{} ORDER BY {} LIMIT {}",
            request.statement.values_query(&leading),
            order.join(", "),
            u64::from(request.rows_max) + 1
        );
        guard::require_single_statement(&sql)?;
        let active = ActiveScope::build(db, &request.scope, &sql)?.map(Arc::new);
        let _user = self.guard.enter(Mode::User);
        self.guard.set_scope(active);
        let read = self.read_matched(db, &sql, keys.len(), deadline);
        self.guard.set_scope(None);
        read
    }

    fn read_matched(
        &self,
        db: &Connection,
        sql: &str,
        keys: usize,
        deadline: Instant,
    ) -> Result<Vec<Matched>, DriverError> {
        let mut statement = db.prepare(sql).map_err(|error| self.map_prepare(&error))?;
        if !statement.readonly() {
            return Err(crate::messages::only_row_reads());
        }
        let width = statement.column_count();
        let mut rows = statement.raw_query();
        let mut matched = Vec::new();
        while let Some(row) = rows.next().map_err(|error| self.map_error(&error))? {
            if let Some(stop) = self.control.check(deadline) {
                return Err(stop.error());
            }
            let mut values = Vec::with_capacity(width);
            for at in 0..width {
                let value = row.get_ref(at).map_err(|error| self.map_error(&error))?;
                values.push(owned(value));
            }
            let new = values.split_off(keys);
            matched.push(Matched {
                key: values,
                values: new,
            });
        }
        Ok(matched)
    }
}

/// Whether a value can stand for a row. SQLite lets a key be missing, and two decimal numbers can
/// look the same when they are not.
fn identifies(value: &StoredValue) -> bool {
    matches!(value, StoredValue::Integer(_) | StoredValue::Text(_))
}
