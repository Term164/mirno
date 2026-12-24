use super::{Ctx, Worker, control::ControlError};
use crate::mysql::{
    account,
    catalog::Listed,
    engine,
    errors::{Phase, is_not_explainable, number},
    grants::Rights,
    locks::{self, ColumnRef, Facts, GeneratedColumn, Outcome, probe_sql},
    plan, rows, value,
};
use crate::stop::Stop;
use crate::{DriverError, ReadScope, SessionRole};
use mirno_contracts::{ErrorCode, QueryParam};
use mysql_async::{Conn, Params, Row, Statement, prelude::Queryable};
use std::{collections::BTreeMap, time::Duration};

/// What the checks after a statement decided.
pub(super) enum Verdict {
    Refused(DriverError),
    /// The locks could not be read or judged.
    Unjudged,
    /// The control connection could not answer, for the reason given.
    Unanswered(ControlError),
}

impl Verdict {
    pub(super) fn into_error(self) -> DriverError {
        match self {
            Self::Refused(error) => error,
            Self::Unjudged
            | Self::Unanswered(
                ControlError::Unreachable | ControlError::Failed | ControlError::RolesDiffer,
            ) => locks::Refusal::ListUnavailable.into_error(),
            Self::Unanswered(ControlError::WrongServer) => DriverError::new(
                ErrorCode::CapabilityDisabled,
                "The server behind this session is not the one it was opened for, so the statement cannot be checked.",
            ),
            Self::Unanswered(ControlError::TimedOut) => DriverError::new(
                ErrorCode::CapabilityDisabled,
                "The server did not answer a check in time, so the statement cannot be checked.",
            ),
        }
    }
}

/// What was true when a checked job began, and what every later check compares with.
pub(super) struct Baseline {
    /// The statement counters of the connection that runs the statement.
    pub(super) counters: BTreeMap<String, u64>,
    /// Metadata locks the server had failed to record so far.
    pub(super) lost: u64,
    /// The roles active on the connection that runs the statement.
    pub(super) roles: String,
}

/// The scope a checked job is held to, with what was true when it began. Every check of a
/// checked job takes these two together.
#[derive(Clone, Copy)]
pub(super) struct Check<'a> {
    pub(super) scope: &'a ReadScope,
    pub(super) base: &'a Baseline,
}

impl<'a> Check<'a> {
    /// The check of a job that began with `baseline`. A job without one is not checked.
    pub(super) fn of(scope: &'a ReadScope, baseline: Option<&'a Baseline>) -> Option<Self> {
        baseline.map(|base| Self { scope, base })
    }
}

/// A statement whose locks were judged before it ran, and what it was allowed under. The checks
/// after it compare with this.
pub(super) struct Admitted<'a> {
    pub(super) check: Check<'a>,
    /// The account's rights as they were when the locks were judged.
    rights: Rights,
    /// `SELECT`s the driver itself issued that the counters must allow for.
    own_selects: u64,
}

/// Whether the server works out the statistics of its catalog anew for a transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Statistics {
    Cached,
    Fresh,
}

/// Whether the locks of a job's statements are compared with its scope.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Checks {
    Skipped,
    Locks,
}

impl Worker {
    pub(super) fn settings_sql(timeout: Duration, statistics: Statistics) -> String {
        let millis = timeout.as_millis().clamp(1, u128::from(u32::MAX));
        let lock_wait = timeout.as_secs().clamp(1, engine::MAX_LOCK_WAIT_SECS);
        let statistics = match statistics {
            Statistics::Fresh => "0",
            Statistics::Cached => "DEFAULT",
        };
        format!(
            "{}; SET SESSION max_execution_time = {millis}, \
             lock_wait_timeout = {lock_wait}, innodb_lock_wait_timeout = {lock_wait}, \
             information_schema_stats_expiry = {statistics}, \
             transaction_isolation = 'REPEATABLE-READ', transaction_read_only = ON, autocommit = ON",
            engine::fixed_session_settings(),
        )
    }

    /// The server and the database must still be the ones this session was made for. Returns the
    /// roles that are active on this connection, read in the same statement.
    pub(super) async fn preflight(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
    ) -> Result<String, DriverError> {
        let row: Option<Row> = self
            .step(
                ctx,
                Phase::Run,
                conn.query_first("SELECT @@server_uuid, DATABASE(), CURRENT_ROLE()"),
            )
            .await?;
        let matches = row.as_ref().is_some_and(|row| {
            rows::text(row, 0) == self.expected_uuid
                && rows::opt_text(row, 1).is_some_and(|d| self.names.same(&d, &self.database))
        });
        match row {
            Some(row) if matches => Ok(rows::opt_text(&row, 2).unwrap_or_default()),
            _ => Err(DriverError::new(
                ErrorCode::IdentityMismatch,
                "This is not the server or database this connection was set up for.",
            )
            .session_lost()),
        }
    }

    pub(super) async fn counters(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
    ) -> Result<BTreeMap<String, u64>, DriverError> {
        self.step(ctx, Phase::Run, account::read_counters(conn))
            .await
    }

    /// Opens the read-only transaction and, when statements are checked, proves the lock list
    /// works by reading the lock list itself.
    pub(super) async fn begin(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        timeout: Duration,
        statistics: Statistics,
        checks: Checks,
    ) -> Result<Option<Baseline>, DriverError> {
        let settings = Self::settings_sql(timeout, statistics);
        self.step(ctx, Phase::Run, conn.query_drop(settings))
            .await?;
        let roles = self.preflight(conn, ctx).await?;
        let baseline = if checks == Checks::Locks {
            // Held until the transaction ends, so the lock list must show it.
            let taken: Option<Option<i64>> = self
                .step(ctx, Phase::Run, conn.query_first(probe_sql(&self.probe)))
                .await?;
            if taken != Some(Some(1)) {
                return Err(locks::Refusal::ListUnavailable.into_error());
            }
            let lost = self
                .shared
                .read_lock_loss()
                .await
                .map_err(|cause| Verdict::Unanswered(cause).into_error())?;
            Some(Baseline {
                counters: self.counters(conn, ctx).await?,
                lost,
                roles,
            })
        } else {
            None
        };
        self.step(
            ctx,
            Phase::Run,
            conn.query_drop("START TRANSACTION READ ONLY"),
        )
        .await?;
        Ok(baseline)
    }

    /// Judges the locks connection `id` holds against the scope, with the account's rights as they
    /// are now, read on the control connection under the roles of connection `id` itself. Returns
    /// those rights.
    pub(super) async fn judge_locks(&self, id: u32, check: Check<'_>) -> Result<Rights, Verdict> {
        let Check { scope, base } = check;
        if !self.lock_list_ok {
            return Err(Verdict::Unjudged);
        }
        let held = self
            .shared
            .read_locks(id, &base.roles)
            .await
            .map_err(Verdict::Unanswered)?;
        // Read after the lock list: a lock that was lost before this point is not in the list.
        let lost = self
            .shared
            .read_lock_loss()
            .await
            .map_err(Verdict::Unanswered)?;
        locks::judge_lock_loss(base.lost, lost)
            .map_err(|refusal| Verdict::Refused(refusal.into_error()))?;
        let (rights, violation) = self
            .shared
            .read_rights(&base.roles)
            .await
            .map_err(Verdict::Unanswered)?;
        if let Some(violation) = violation {
            return Err(Verdict::Refused(
                locks::Refusal::Account(violation).into_error(),
            ));
        }
        let too_many = || Verdict::Refused(locks::Refusal::TooManyObjects.into_error());
        let mut views: Option<Vec<String>> = None;
        let mut generated: Option<Vec<GeneratedColumn>> = None;
        let mut columns: Option<Vec<ColumnRef>> = None;
        loop {
            let facts = Facts {
                database: &self.database,
                probe: &self.probe,
                names: self.names,
                rights: &rights,
                views: views.as_deref(),
                generated: generated.as_deref(),
                columns: columns.as_deref(),
            };
            match locks::judge(&held, scope, &facts) {
                Outcome::Allowed => return Ok(rights),
                Outcome::Refused(refusal) => return Err(Verdict::Refused(refusal.into_error())),
                Outcome::NeedViews => {
                    views = match self.shared.read_views(&self.database, &base.roles).await {
                        Ok(Listed::Complete(found)) => Some(found),
                        Ok(Listed::TooMany) => return Err(too_many()),
                        Err(cause) => return Err(Verdict::Unanswered(cause)),
                    };
                }
                Outcome::NeedGenerated => {
                    generated = match self
                        .shared
                        .read_generated(&self.database, &base.roles)
                        .await
                    {
                        Ok(Listed::Complete(found)) => Some(found),
                        Ok(Listed::TooMany) => return Err(too_many()),
                        Err(cause) => return Err(Verdict::Unanswered(cause)),
                    };
                }
                Outcome::NeedColumns => {
                    columns = match self.shared.read_columns(&self.database, &base.roles).await {
                        Ok(Listed::Complete(found)) => Some(found),
                        Ok(Listed::TooMany) => return Err(too_many()),
                        Err(cause) => return Err(Verdict::Unanswered(cause)),
                    };
                }
            }
        }
    }

    /// Runs after the statement is prepared and before it runs. `EXPLAIN` opens every table the
    /// statement names, in branches that never run, behind views and inside functions, and the
    /// transaction keeps those locks, so a statement outside the scope is refused before it
    /// returns a row. `EXPLAIN` is not free of evaluation: the server reads constant tables and
    /// evaluates constant subqueries while it plans, so this check is not silent about data.
    /// (Preparing alone leaves no lock behind. The server was asked.) The `EXPLAIN` is one
    /// `Com_select`, which the counter check after the statement allows for.
    ///
    /// The plan is the second witness, in the form `FORMAT=JSON`: it names every table the
    /// statement reads, constant ones and those in subqueries included. Tables that take no lock
    /// leave no trace in the lock list, and the plan names the alias and not the table, so it
    /// cannot say which table a node is. It can say whether the node is an engine table, and a
    /// node that is not one is refused. A view over tables the account cannot read cannot be
    /// explained and is refused, and every other failure gets one fixed answer.
    pub(super) async fn precheck<'a>(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        check: Check<'a>,
        sql: &str,
        params: &[QueryParam],
    ) -> Result<Admitted<'a>, DriverError> {
        let fixed = |lost: bool| {
            let mut error = DriverError::new(
                ErrorCode::DatabaseError,
                "The statement could not be completed.",
            );
            error.session_lost = lost;
            error
        };
        // The server did not stop in time. A stop that the caller asked for keeps its answer, and
        // every other cause gets the fixed error.
        let gave_up = || match ctx.pending_stop() {
            Some(stop) if stop != Stop::Timeout => self.gave_up(ctx),
            _ => fixed(true),
        };
        let statement = match self
            .drive(ctx, conn.prep(format!("EXPLAIN FORMAT=JSON {sql}")))
            .await
        {
            None => return Err(gave_up()),
            Some(Ok(statement)) => statement,
            // Statements that cannot be explained are not reads.
            Some(Err(mysql_async::Error::Server(failure))) if is_not_explainable(failure.code) => {
                return Err(locks::Refusal::NotARead.into_error());
            }
            // The server will not explain a view over tables the account cannot read, and holds
            // no lock for it, so the tables it touches cannot be checked.
            Some(Err(mysql_async::Error::Server(failure)))
                if failure.code == number::ER_VIEW_NO_EXPLAIN =>
            {
                return Err(locks::Refusal::UnreadableView.into_error());
            }
            Some(Err(error)) => {
                return Err(match ctx.pending_stop() {
                    Some(stop) => stop.error(),
                    None => fixed(error.is_fatal()),
                });
            }
        };
        let planned = match Self::bind(&statement, params) {
            Ok(bound) => {
                self.drive(ctx, conn.exec::<Row, _, _>(&statement, bound))
                    .await
            }
            Err(error) => {
                let _ = conn.close(statement).await;
                return Err(error);
            }
        };
        let _ = conn.close(statement).await;
        let plan = match planned {
            None => return Err(gave_up()),
            Some(Ok(found)) => found.first().map(|row| rows::text(row, 0)),
            // It failed after it took its locks. Those say where it was headed, and then the
            // refusal is the answer. Otherwise the answer is the one a plan that is not accepted
            // gets, so that neither says what a constant subquery found.
            Some(Err(error)) => {
                if let Some(stop) = ctx.pending_stop() {
                    return Err(stop.error());
                }
                return Err(match self.judge_locks(conn.id(), check).await {
                    Err(Verdict::Refused(refusal)) => refusal,
                    Ok(_) if !error.is_fatal() => locks::Refusal::PlanNotProven.into_error(),
                    Ok(_) | Err(Verdict::Unjudged | Verdict::Unanswered(_)) => {
                        fixed(error.is_fatal())
                    }
                });
            }
        };
        let rights = self
            .judge_locks(conn.id(), check)
            .await
            .map_err(Verdict::into_error)?;
        if !plan.as_deref().is_some_and(plan::only_engine_tables) {
            return Err(locks::Refusal::PlanNotProven.into_error());
        }
        Ok(Admitted {
            check,
            rights,
            own_selects: locks::PRECHECK_SELECTS,
        })
    }

    /// Compares what the statement did with the scope. Reads the lock list on the control
    /// connection and the counters on the connection that ran it, after it finished. The rights it
    /// was admitted under must be the rights it ran under.
    pub(super) async fn verify(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        admitted: &Admitted<'_>,
    ) -> Result<(), DriverError> {
        // The lock list comes first: reading the counters takes a lock of its own.
        let now = self
            .judge_locks(conn.id(), admitted.check)
            .await
            .map_err(Verdict::into_error)?;
        if now != admitted.rights {
            return Err(locks::Refusal::RightsChanged.into_error());
        }
        let after = self.counters(conn, ctx).await?;
        locks::judge_counters(&admitted.check.base.counters, &after, admitted.own_selects)
            .map_err(locks::Refusal::into_error)
    }

    /// A checked statement that failed or timed out says nothing about tables outside the scope.
    /// What its locks say is judged first: a refusal replaces the error, and locks that cannot be
    /// judged give one fixed error. Only a statement whose locks are inside the scope reports why
    /// it failed.
    pub(super) async fn mask_failure(
        &self,
        conn: &Conn,
        check: Check<'_>,
        error: DriverError,
    ) -> DriverError {
        if error.session_lost || error.code == ErrorCode::Cancelled {
            return error;
        }
        match self.judge_locks(conn.id(), check).await {
            Ok(_) => error,
            Err(Verdict::Refused(refusal)) => refusal,
            Err(Verdict::Unjudged | Verdict::Unanswered(_)) => DriverError::new(
                ErrorCode::DatabaseError,
                "The statement could not be completed.",
            ),
        }
    }

    /// Prepares a statement. A statement that does not prepare leaves no lock behind, because the
    /// server releases what it opened when the statement fails, so nothing has judged which tables
    /// it names. Under a restricted scope the error is therefore one of the few that depend on the
    /// text alone, or one fixed answer, see [`Phase::PrepareChecked`]: a guess at a column of a
    /// table outside the scope gets the same answer as a guess at a column that is not there.
    /// Without a restriction there is nothing to keep out and the server's own message is shown.
    pub(super) async fn prepare(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        sql: &str,
        scope: &ReadScope,
    ) -> Result<Statement, DriverError> {
        let phase = if scope.is_open() {
            Phase::Prepare
        } else {
            Phase::PrepareChecked
        };
        self.step(ctx, phase, conn.prep(sql)).await
    }

    pub(super) fn bind(
        statement: &Statement,
        params: &[QueryParam],
    ) -> Result<Params, DriverError> {
        let wanted = usize::from(statement.num_params());
        crate::binding::check_arity(wanted, params)?;
        if wanted == 0 {
            return Ok(Params::Empty);
        }
        let mut values = Vec::with_capacity(wanted);
        for param in params {
            if let Some(cell) = &param.value {
                values.push(value::to_param(cell)?);
            }
        }
        Ok(Params::Positional(values))
    }

    pub(super) fn checks_for(&self, scope: &ReadScope) -> Checks {
        if self.role == SessionRole::AgentReader || !scope.is_open() {
            Checks::Locks
        } else {
            Checks::Skipped
        }
    }
}
