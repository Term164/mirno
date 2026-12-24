//! What a change means, and how rows stand to it later. Both only read.

use super::{Check, Checks, Ctx, Statistics, Worker};
use crate::{
    ChangeRequest, ChangeSet, Compared, DriverError, ReadScope, Resolved,
    change::common::{
        Facts, Matched, RowLock, Unfit, columns_not_told_apart, count_fits, positions,
    },
    messages::change as say,
    messages::label,
    mysql::{
        account::quote,
        change::{Chosen, RowReader, Shape, read_matched},
        errors::Phase,
        names::maybe_same,
    },
};
use mirno_contracts::ErrorCode;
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
        let mut names: Vec<String> = statement
            .assignments
            .iter()
            .map(|(name, _)| name.clone())
            .collect();
        let asked = shape.changeable(&names)?;
        let stamped = shape.stamped(&asked);
        names.extend(stamped.iter().cloned());
        let chosen = shape.changeable(&names)?;
        Ok(Self {
            shape,
            chosen,
            stamped,
        })
    }

    fn notes(&self) -> Vec<String> {
        self.stamped
            .iter()
            .map(|column| {
                format!(
                    "The table sets {} on every change. It gets the time of this preview.",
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
        let asked = request.statement.assignments.len();
        // One row more than allowed is read, to know that there are too many.
        let sql = first.shape.matched_rows(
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
        let (bytes_max, asked) = (request.value_max_bytes, request.statement.assignments.len());
        let matched: Result<Vec<Matched>, Unfit> = count_fits(rows.len(), request.rows_max)
            .and_then(|()| {
                rows.iter()
                    .map(|row| read_matched(row, shape, chosen, asked, bytes_max))
                    .collect()
            });
        let matched = match matched {
            Ok(matched) => matched,
            Err(unfit) => return Ok(unfit.into()),
        };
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
        let found = self
            .step(ctx, Phase::Run, reader.standing(conn, &matched))
            .await?;
        let facts = Facts {
            sql: shape.update_row(chosen),
            key_columns: shape.key_names(),
            changed_columns,
            definition,
            table: shape.table.clone(),
            compared_columns: compared,
        };
        Ok(facts.settle(matched, found, &at, asked, subject.notes()))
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
                let chosen = shape.changeable(&set.changed_columns).ok()?;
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
