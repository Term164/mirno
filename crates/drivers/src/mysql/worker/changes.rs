//! What a change means, and how rows stand to it later. Both only read.

use super::{Check, Checks, Ctx, Statistics, Worker};
use crate::{
    ChangeRequest, ChangeSet, ChangedRow, Compared, DriverError, ReadScope, Resolved, StoredValue,
    change::common::{
        Facts, Matched, RowLock, Standing, Unfit, columns_not_told_apart, count_fits, deleted_row,
        new_row, picked, positions,
    },
    messages::change as say,
    messages::label,
    mysql::{
        account::quote,
        change::{Adding, Chosen, Leading, RowReader, Shape, read_matched, refers},
        errors::Phase,
        names::maybe_same,
    },
};
use mirno_contracts::{ChangeAction, ErrorCode};
use mirno_policy::ChangeStatement;
use mysql_async::{Conn, Row, prelude::Queryable};
use std::time::Duration;

/// The server guesses in a SELECT where it refuses in an UPDATE, and says so with a warning.
const GUESSED: &str = "A value in this change does not have the type it is used as, so the server would have to guess. Write each value in the type of its column.";

/// The table and the columns a change is about, once both are known to fit.
struct Subject {
    shape: Shape,
    /// First the columns that the statement sets, then those that the table sets along with them.
    chosen: Chosen,
    stamped: Vec<String>,
    /// See [`ChangeSet::filled_in`].
    filled_in: Vec<String>,
}

/// What stands before the new values of a row.
fn leading(action: ChangeAction) -> Leading {
    if action == ChangeAction::Insert {
        Leading::Place
    } else {
        Leading::Key
    }
}

impl Subject {
    fn of(shape: Shape, statement: &ChangeStatement, scope: &ReadScope) -> Result<Self, Unfit> {
        // The account may not read such a column, so nobody would see a trigger change it.
        let restricted = scope.denied_columns.iter().any(|denied| {
            denied.table.as_ref().map_or_else(
                || shape.has_column(&denied.column),
                |table| maybe_same(&table.name, &shape.table.name),
            )
        });
        if restricted {
            return Err(Unfit(format!(
                "{} has a restricted column. On MySQL a trigger could change it without a trace, so Mirno does not change this table.",
                label(&shape.table.name)
            )));
        }
        let shape = shape.seen_whole("the account that reads")?;
        let mut names = statement.columns();
        match statement.action() {
            ChangeAction::Update => {}
            ChangeAction::Insert => {
                shape.rest()?;
                let Adding {
                    given,
                    stamped,
                    filled_in,
                } = shape.adding(&names)?;
                return Ok(Self {
                    shape,
                    chosen: given,
                    stamped,
                    filled_in,
                });
            }
            ChangeAction::Delete => {
                shape.rest()?;
                return Ok(Self {
                    shape,
                    chosen: Chosen::default(),
                    stamped: Vec::new(),
                    filled_in: Vec::new(),
                });
            }
        }
        let asked = shape.changeable(&names)?;
        let stamped = shape.stamped(&asked);
        names.extend(stamped.iter().cloned());
        let chosen = shape.changeable(&names)?;
        Ok(Self {
            shape,
            chosen,
            stamped,
            filled_in: Vec::new(),
        })
    }

    fn notes(&self, action: ChangeAction) -> Vec<String> {
        let when = if action == ChangeAction::Insert {
            "when a row is added"
        } else {
            "on every change"
        };
        self.stamped
            .iter()
            .map(|column| {
                format!(
                    "The table sets {} {when}. It gets the time of this preview.",
                    label(column)
                )
            })
            .collect()
    }
}

impl Worker {
    async fn subject(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        request: &ChangeRequest,
    ) -> Result<Result<Subject, Unfit>, DriverError> {
        let statement = &request.statement;
        let shape = self
            .step(
                ctx,
                Phase::Run,
                Shape::load(conn, &statement.table, &self.database, self.names),
            )
            .await?;
        Ok(shape.and_then(|shape| Subject::of(shape, statement, &request.scope)))
    }

    pub(super) async fn resolve_change(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        request: &ChangeRequest,
    ) -> Result<Resolved, DriverError> {
        // In a transaction of its own, so that its locks are not taken for those of the caller's
        // text.
        self.begin(
            conn,
            ctx,
            request.timeout,
            Statistics::Cached,
            Checks::Skipped,
        )
        .await?;
        let first = match self.subject(conn, ctx, request).await? {
            Ok(subject) => subject,
            Err(unfit) => return Ok(unfit.into()),
        };
        self.step(ctx, Phase::Run, conn.query_drop("ROLLBACK"))
            .await?;

        let keys: Vec<String> = first.shape.key_names().iter().map(|n| quote(n)).collect();
        let asked = request.statement.columns().len();
        // One row more than allowed is read, to know that there are too many.
        let sql = first.shape.matched_rows(
            leading(request.statement.action()),
            &first.chosen,
            asked,
            &request.statement.values_query(&keys),
            u64::from(request.rows_max) + 1,
            request.value_max_bytes,
        );
        let checks = self.checks_for(&request.scope);
        let baseline = self
            .begin(conn, ctx, request.timeout, Statistics::Cached, checks)
            .await?;
        let statement = self.prepare(conn, ctx, &sql, &request.scope).await?;
        let check = Check::of(&request.scope, baseline.as_ref());
        let (rows, warnings) = self.collect(conn, ctx, statement, &sql, &[], check).await?;
        if warnings > 0 {
            return Ok(Resolved::refused(GUESSED));
        }
        // Everything after this comes from the state of the database that these rows are of.
        let compared = first.shape.readable_names();
        let subject = match self.subject(conn, ctx, request).await? {
            Ok(subject)
                if subject.shape.readable_names() == compared
                    && subject.shape.definition(&compared) == first.shape.definition(&compared) =>
            {
                subject
            }
            _ => {
                return Err(DriverError::new(
                    ErrorCode::Conflict,
                    say::ALTERED_WHILE_READ,
                ));
            }
        };
        self.settle(conn, ctx, &rows, &subject, request).await
    }

    /// Reads the matched rows as they are and puts the change together.
    async fn settle(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        rows: &[Row],
        subject: &Subject,
        request: &ChangeRequest,
    ) -> Result<Resolved, DriverError> {
        let Subject { shape, chosen, .. } = subject;
        let action = request.statement.action();
        let (bytes_max, asked) = (request.value_max_bytes, request.statement.columns().len());
        let matched: Result<Vec<Matched>, Unfit> = count_fits(rows.len(), request.rows_max)
            .and_then(|()| {
                rows.iter()
                    .map(|row| read_matched(row, leading(action), shape, chosen, asked, bytes_max))
                    .collect()
            });
        let matched = match matched {
            Ok(matched) => matched,
            Err(unfit) => return Ok(unfit.into()),
        };
        match action {
            ChangeAction::Update => {}
            ChangeAction::Insert => {
                return self
                    .settle_new(conn, ctx, matched, subject, bytes_max)
                    .await;
            }
            ChangeAction::Delete => {
                return self
                    .settle_deleted(conn, ctx, matched, subject, bytes_max)
                    .await;
            }
        }
        let compared = shape.readable_names();
        let changed_columns = shape.chosen_names(chosen);
        let at = positions(&changed_columns, &compared).ok_or_else(columns_not_told_apart)?;
        let definition = shape
            .definition(&compared)
            .ok_or_else(columns_not_told_apart)?;
        let reader = RowReader {
            shape,
            chosen,
            compared: &compared,
            bytes_max,
            lock: RowLock::Free,
        };
        let keys: Vec<&[StoredValue]> = matched.iter().map(|row| row.key.as_slice()).collect();
        let found = self
            .step(ctx, Phase::Run, reader.standing(conn, &keys))
            .await?;
        let facts = Facts {
            action,
            filled_in: Vec::new(),
            inverse_sql: None,
            sql: shape.update_row(chosen),
            key_columns: shape.key_names(),
            changed_columns,
            definition,
            table: shape.table.clone(),
            compared_columns: compared,
        };
        Ok(facts.settle(matched, found, &at, asked, subject.notes(action)))
    }

    /// The rows with these keys as they are, with every column besides the key.
    async fn whole_rows(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        shape: &Shape,
        rest: &Chosen,
        keys: &[&[StoredValue]],
        bytes_max: usize,
    ) -> Result<Vec<Option<Standing>>, DriverError> {
        let reader = RowReader {
            shape,
            chosen: rest,
            compared: &shape.readable_names(),
            bytes_max,
            lock: RowLock::Free,
        };
        self.step(ctx, Phase::Run, reader.standing(conn, keys))
            .await
    }

    /// Rows that go are kept whole, and nothing may go or change along with them.
    async fn settle_deleted(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        matched: Vec<Matched>,
        Subject { shape, .. }: &Subject,
        bytes_max: usize,
    ) -> Result<Resolved, DriverError> {
        let rest = match shape.rest() {
            Ok(rest) => rest,
            Err(unfit) => return Ok(unfit.into()),
        };
        let keys: Vec<&[StoredValue]> = matched.iter().map(|row| row.key.as_slice()).collect();
        let found = self
            .whole_rows(conn, ctx, shape, &rest, &keys, bytes_max)
            .await?;
        let mut rows = Vec::with_capacity(found.len());
        for (row, found) in matched.into_iter().zip(found) {
            let Some(found) = found else {
                return Ok(Resolved::refused(say::KEY_NOT_ONE_ROW));
            };
            match found.before {
                Ok(before) => rows.push(deleted_row(row.key, before, found.marks.print())),
                Err(_) => return Ok(Resolved::refused(say::not_put_back(bytes_max))),
            }
        }
        // Rows of the same table can go in the same change, children first. The writer sees that.
        for referrer in shape.referrers().iter().filter(|referrer| !referrer.own) {
            for row in &rows {
                let asked = refers(conn, referrer, row, RowLock::Free);
                if self.step(ctx, Phase::Run, asked).await? {
                    return Ok(Resolved::refused(say::rows_refer(&referrer.table)));
                }
            }
        }
        let compared = shape.readable_names();
        let facts = Facts {
            action: ChangeAction::Delete,
            sql: shape.delete_row(),
            inverse_sql: Some(shape.insert_row(&[])),
            key_columns: shape.key_names(),
            changed_columns: shape.chosen_names(&rest),
            filled_in: Vec::new(),
            definition: shape
                .definition(&compared)
                .ok_or_else(columns_not_told_apart)?,
            table: shape.table.clone(),
            compared_columns: compared,
        };
        Ok(facts.resolve(rows, 0, Vec::new()))
    }

    async fn settle_new(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        matched: Vec<Matched>,
        subject: &Subject,
        bytes_max: usize,
    ) -> Result<Resolved, DriverError> {
        let shape = &subject.shape;
        let rest = match shape.rest() {
            Ok(rest) => rest,
            Err(unfit) => return Ok(unfit.into()),
        };
        let given = shape.chosen_names(&subject.chosen);
        let (keys, others) = (shape.key_names(), shape.chosen_names(&rest));
        let rows: Vec<ChangedRow> = matched
            .iter()
            .map(|row| {
                new_row(
                    picked(&keys, &given, &row.after),
                    picked(&others, &given, &row.after),
                )
            })
            .collect();
        if !keys.iter().any(|key| subject.filled_in.contains(key)) {
            let keys: Vec<&[StoredValue]> = rows.iter().map(|row| row.key.as_slice()).collect();
            let found = self
                .whole_rows(conn, ctx, shape, &rest, &keys, bytes_max)
                .await?;
            if found.iter().any(Option::is_some) {
                return Ok(Resolved::refused(say::KEY_TAKEN));
            }
        }
        let compared = shape.readable_names();
        let facts = Facts {
            action: ChangeAction::Insert,
            sql: shape.insert_row(&subject.filled_in),
            inverse_sql: Some(shape.delete_row()),
            key_columns: keys,
            changed_columns: others,
            filled_in: subject.filled_in.clone(),
            definition: shape
                .definition(&compared)
                .ok_or_else(columns_not_told_apart)?,
            table: shape.table.clone(),
            compared_columns: compared,
        };
        Ok(facts.resolve(rows, 0, subject.notes(ChangeAction::Insert)))
    }

    /// Says how the rows of a change are now.
    pub(super) async fn compare_change(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        set: &ChangeSet,
        bytes_max: usize,
        timeout: Duration,
    ) -> Result<Compared, DriverError> {
        self.begin(conn, ctx, timeout, Statistics::Cached, Checks::Skipped)
            .await?;
        let shape = self
            .step(
                ctx,
                Phase::Run,
                Shape::load(conn, &set.table, &self.database, self.names),
            )
            .await?;
        let fitting = shape
            .ok()
            .filter(|shape| {
                shape.definition(&set.compared_columns).as_ref() == Some(&set.definition)
            })
            .and_then(|shape| {
                let chosen = shape.columns_of(set)?;
                Some((shape, chosen))
            });
        let Some((shape, chosen)) = fitting else {
            return Ok(Compared::TableChanged);
        };
        let reader = RowReader {
            shape: &shape,
            chosen: &chosen,
            compared: &set.compared_columns,
            bytes_max,
            lock: RowLock::Free,
        };
        self.step(ctx, Phase::Run, reader.compare(conn, set))
            .await
            .map(Compared::Rows)
    }
}
