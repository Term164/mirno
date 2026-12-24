//! Finds out what a change means, and how rows stand to it later. Reads only.

use super::super::{
    guard::{self, Mode},
    scope::ActiveScope,
    worker::Ctx,
};
use super::{
    quoted,
    rows::{Found, RowReader, Scratch, bound, owned, stored},
    shape::{Referrer, Shape},
};
use crate::{
    ChangeRequest, ChangeSet, ChangedRow, Compared, DriverError, Resolved, StoredValue,
    change::common::{Facts, Unfit, count_fits, deleted_row, new_row, picked},
    messages::change as say,
};
use mirno_contracts::{ChangeAction, ErrorCode};
use rusqlite::{Connection, params_from_iter, types::Value};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// The keys of the rows a change matches, with the new values before the columns settle them.
struct Matched {
    key: Vec<Value>,
    values: Vec<Value>,
}

const KEY_UNFIT: &str = "A row has a key that is missing, binary or not a whole number or text, so it cannot be named for certain.";

/// One look at what a change means.
struct Look<'a> {
    ctx: &'a Ctx,
    db: &'a Connection,
    request: &'a ChangeRequest,
    deadline: Instant,
}

/// What stands for a change once its rows are known.
fn ready(
    shape: Shape,
    facts: impl FnOnce(&Shape) -> Facts,
    rows: Vec<ChangedRow>,
    unchanged: u32,
) -> Resolved {
    let booleans = shape.booleans();
    let mut resolved = facts(&shape).resolve(rows, unchanged, Vec::new());
    if let Resolved::Ready { set, .. } = &mut resolved {
        set.booleans = booleans;
    }
    resolved
}

impl Look<'_> {
    fn engine(&self, error: &rusqlite::Error) -> DriverError {
        self.ctx.map_error(error)
    }

    /// As a person is shown them. `None` when one cannot be shown in full.
    fn show<'v>(&self, values: impl IntoIterator<Item = &'v Value>) -> Option<Vec<StoredValue>> {
        values
            .into_iter()
            .map(|value| stored(value, self.request.value_max_bytes))
            .collect()
    }

    fn key(&self, key: &[Value]) -> Option<Vec<StoredValue>> {
        self.show(key).filter(|key| key.iter().all(identifies))
    }

    fn matched(&self, leading: &[String]) -> Result<Result<Vec<Matched>, Unfit>, DriverError> {
        let matched = self
            .ctx
            .matched_rows(self.db, self.request, leading, self.deadline)?;
        Ok(count_fits(matched.len(), self.request.rows_max).map(|()| matched))
    }

    fn at_update(&self, shape: Shape) -> Result<Resolved, DriverError> {
        let engine = |error: rusqlite::Error| self.engine(&error);
        let names = self.request.statement.columns();
        let changed = match shape.changeable(self.db, &names).map_err(engine)? {
            Ok(changed) => changed,
            Err(unfit) => return Ok(unfit.into()),
        };
        let matched = match self.matched(&shape.key_names())? {
            Ok(matched) => matched,
            Err(unfit) => return Ok(unfit.into()),
        };
        let scratch = Scratch::new(&shape.affinities(&changed)).map_err(engine)?;
        let mut reader = RowReader::new(self.db, &shape).map_err(engine)?;
        let mut rows: Vec<ChangedRow> = Vec::with_capacity(matched.len());
        let mut unchanged = 0;
        for Matched { key, values } in matched {
            let Some(key) = self.key(&key) else {
                return Ok(Resolved::refused(KEY_UNFIT));
            };
            let Found::One(row) = reader.read(&key).map_err(engine)? else {
                return Ok(Resolved::refused(say::KEY_NOT_ONE_ROW));
            };
            let values = scratch.settle(values).map_err(engine)?;
            let print_before = row.print();
            let print_after = row.print_with(changed.positions(), &values);
            if print_before == print_after {
                unchanged += 1;
                continue;
            }
            let before = self.show(row.picked(changed.positions()));
            let (Some(before), Some(after)) = (before, self.show(&values)) else {
                return Ok(Resolved::refused(self.not_shown()));
            };
            rows.push(ChangedRow {
                key,
                before,
                after,
                digest_before: print_before.digest,
                digest_after: print_after.digest,
                columns_before: print_before.columns,
                columns_after: print_after.columns,
            });
        }
        drop(reader);
        let facts = |shape: &Shape| Facts {
            action: ChangeAction::Update,
            sql: shape.update_row(&changed),
            inverse_sql: None,
            key_columns: shape.key_names(),
            changed_columns: shape.chosen_names(&changed),
            filled_in: Vec::new(),
            definition: shape.definition.clone(),
            table: shape.table.clone(),
            compared_columns: Vec::new(),
        };
        Ok(ready(shape, facts, rows, unchanged))
    }

    fn not_shown(&self) -> String {
        format!(
            "A value that would change is binary or longer than {} bytes, so it cannot be shown in full.",
            self.request.value_max_bytes
        )
    }

    /// Rows that go are kept whole, and nothing may go or change along with them.
    fn at_delete(&self, shape: Shape) -> Result<Resolved, DriverError> {
        let engine = |error: rusqlite::Error| self.engine(&error);
        let matched = match self.matched(&shape.key_names())? {
            Ok(matched) => matched,
            Err(unfit) => return Ok(unfit.into()),
        };
        let rest = shape.rest();
        let mut reader = RowReader::new(self.db, &shape).map_err(engine)?;
        let mut rows = Vec::with_capacity(matched.len());
        for Matched { key, .. } in matched {
            let Some(key) = self.key(&key) else {
                return Ok(Resolved::refused(KEY_UNFIT));
            };
            let Found::One(row) = reader.read(&key).map_err(engine)? else {
                return Ok(Resolved::refused(say::KEY_NOT_ONE_ROW));
            };
            let Some(before) = self.show(row.picked(rest.positions())) else {
                return Ok(Resolved::refused(say::not_put_back(
                    self.request.value_max_bytes,
                )));
            };
            rows.push(deleted_row(key, before, row.print()));
        }
        drop(reader);
        // Rows of the same table can go in the same change, children first. The writer sees that.
        for referrer in shape.referrers(self.db).map_err(engine)? {
            if !referrer.own && refers(self.db, &referrer, &rows).map_err(engine)? {
                return Ok(Resolved::refused(say::rows_refer(&referrer.table)));
            }
        }
        let facts = |shape: &Shape| Facts {
            action: ChangeAction::Delete,
            sql: shape.delete_row(),
            inverse_sql: Some(shape.insert_row(&[])),
            key_columns: shape.key_names(),
            changed_columns: shape.chosen_names(&rest),
            filled_in: Vec::new(),
            definition: shape.definition.clone(),
            table: shape.table.clone(),
            compared_columns: Vec::new(),
        };
        Ok(ready(shape, facts, rows, 0))
    }

    fn at_insert(&self, shape: Shape) -> Result<Resolved, DriverError> {
        let engine = |error: rusqlite::Error| self.engine(&error);
        let adding = match shape.adding(&self.request.statement.columns()) {
            Ok(adding) => adding,
            Err(unfit) => return Ok(unfit.into()),
        };
        // A new row starts with its place, where another one starts with its key.
        let matched = match self.matched(&["place".to_owned()])? {
            Ok(matched) => matched,
            Err(unfit) => return Ok(unfit.into()),
        };
        let scratch = Scratch::new(&shape.affinities(&adding.given)).map_err(engine)?;
        let mut reader = RowReader::new(self.db, &shape).map_err(engine)?;
        let given = shape.chosen_names(&adding.given);
        let (keys, rest) = (shape.key_names(), shape.chosen_names(&shape.rest()));
        let mut rows = Vec::with_capacity(matched.len());
        for Matched { values, .. } in matched {
            let values = scratch.settle(values).map_err(engine)?;
            let Some(values) = self.show(&values) else {
                return Ok(Resolved::refused(self.not_shown()));
            };
            if shape.missing(&adding.given, |at| values[at] == StoredValue::Null) {
                return Ok(Resolved::refused(say::BREAKS_NOT_NULL));
            }
            let key = picked(&keys, &given, &values);
            // The database gives the others, and says which.
            let given_keys = || {
                keys.iter()
                    .zip(&key)
                    .filter(|(name, _)| !adding.filled_in.contains(name))
                    .map(|(_, value)| value)
            };
            if !given_keys().all(identifies) {
                return Ok(Resolved::refused(KEY_UNFIT));
            }
            if shape.is_numbered() && given_keys().any(|v| !matches!(v, StoredValue::Integer(_))) {
                return Ok(Resolved::refused(say::NOT_OF_TYPE));
            }
            let is_known = given_keys().count() == keys.len();
            if is_known && !matches!(reader.read(&key).map_err(engine)?, Found::Gone) {
                return Ok(Resolved::refused(say::KEY_TAKEN));
            }
            rows.push(new_row(key, picked(&rest, &given, &values)));
        }
        drop(reader);
        let facts = |shape: &Shape| Facts {
            action: ChangeAction::Insert,
            sql: shape.insert_row(&adding.filled_in),
            inverse_sql: Some(shape.delete_row()),
            key_columns: keys,
            changed_columns: rest,
            filled_in: adding.filled_in,
            definition: shape.definition.clone(),
            table: shape.table.clone(),
            compared_columns: Vec::new(),
        };
        Ok(ready(shape, facts, rows, 0))
    }
}

/// Whether a row of the table with the foreign key refers to one of `rows`.
pub(super) fn refers(
    db: &Connection,
    referrer: &Referrer,
    rows: &[ChangedRow],
) -> rusqlite::Result<bool> {
    let mut question = db.prepare(&referrer.sql)?;
    for row in rows {
        if question.query_row(params_from_iter(row.key.iter().map(bound)), |row| {
            row.get(0)
        })? {
            return Ok(true);
        }
    }
    Ok(false)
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
            let Some(changed) = shape.columns_of(db, set).map_err(engine)? else {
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
        let shape = match Shape::load(db, &request.statement.table).map_err(engine)? {
            Ok(shape) => shape,
            Err(unfit) => return Ok(unfit.into()),
        };
        let look = Look {
            ctx: self,
            db,
            request,
            deadline,
        };
        match request.statement.action() {
            ChangeAction::Update => look.at_update(shape),
            ChangeAction::Insert => look.at_insert(shape),
            ChangeAction::Delete => look.at_delete(shape),
        }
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
