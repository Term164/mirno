//! The task that owns the connection, and the control connection that stops statements.

use super::{
    Established, account,
    catalog,
    errors::{Phase, map},
    grants::Rights,
    guard::engine,
    locks::{self, Facts, GeneratedColumn, LockRow, Outcome, probe_sql},
    names::Names,
    plan, rows,
    transport::LocalRoute,
    value,
};
use crate::{
    Credentials, DriverError, DriverEvent, QueryStats, ReadQuery, ReadScope, ServerEndpoint,
    SessionRole,
};
use mirno_contracts::{
    Cell, CatalogTable, ColumnType, ErrorCode, ExplainNode, QueryParam, ResultColumn,
    TruncationReason,
};
use mysql_async::{
    BinaryProtocol, Column, Conn, Params, QueryResult, Row, Statement, prelude::Queryable,
};
use std::{
    collections::BTreeMap,
    future::Future,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Notify, mpsc, oneshot},
    time::Instant,
};

/// What the caller can change about a running job.
pub(super) struct JobFlags {
    pub cancelled: AtomicBool,
    /// The caller stopped waiting.
    pub abandoned: AtomicBool,
    pub wake: Notify,
}

impl JobFlags {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            cancelled: AtomicBool::new(false),
            abandoned: AtomicBool::new(false),
            wake: Notify::new(),
        })
    }
}

pub(super) enum Job {
    Verify {
        id: u64,
        flags: Arc<JobFlags>,
        reply: oneshot::Sender<Result<(), DriverError>>,
    },
    Query {
        id: u64,
        flags: Arc<JobFlags>,
        query: ReadQuery,
        sink: mpsc::Sender<DriverEvent>,
        reply: oneshot::Sender<Result<QueryStats, DriverError>>,
    },
    Catalog {
        id: u64,
        flags: Arc<JobFlags>,
        timeout: Duration,
        reply: oneshot::Sender<Result<Vec<CatalogTable>, DriverError>>,
    },
    Explain {
        id: u64,
        flags: Arc<JobFlags>,
        sql: String,
        params: Vec<QueryParam>,
        scope: ReadScope,
        timeout: Duration,
        reply: oneshot::Sender<Result<(Vec<ExplainNode>, String), DriverError>>,
    },
}

struct Control {
    conn: Conn,
    _route: LocalRoute,
}

struct Running {
    job: u64,
    conn_id: u32,
    flags: Arc<JobFlags>,
}

/// State shared by the worker, the session and its cancel handle.
pub(super) struct Shared {
    server: ServerEndpoint,
    credentials: Credentials,
    control: tokio::sync::Mutex<Option<Control>>,
    running: tokio::sync::Mutex<Option<Running>>,
}

impl Shared {
    pub fn new(
        server: ServerEndpoint,
        credentials: Credentials,
        control: (Conn, LocalRoute),
    ) -> Arc<Self> {
        Arc::new(Self {
            server,
            credentials,
            control: tokio::sync::Mutex::new(Some(Control {
                conn: control.0,
                _route: control.1,
            })),
            running: tokio::sync::Mutex::new(None),
        })
    }

    async fn begin(&self, job: u64, conn_id: u32, flags: Arc<JobFlags>) {
        *self.running.lock().await = Some(Running {
            job,
            conn_id,
            flags,
        });
    }

    /// Waits for a kill that is in flight, so a kill never lands after the next job has begun.
    async fn finish(&self, job: u64) {
        let mut running = self.running.lock().await;
        if running.as_ref().is_some_and(|r| r.job == job) {
            *running = None;
        }
    }

    /// Kills whatever the job's connection is running. True when the server accepted the kill.
    async fn kill_running(&self, job: u64) -> bool {
        let running = self.running.lock().await;
        match running.as_ref() {
            Some(r) if r.job == job => self.kill(r.conn_id).await,
            _ => false,
        }
    }

    /// Cancels the running job, if there is one: marks it and kills its statement. The lock on
    /// the running job is held until the server has answered, and a job ends only under the same
    /// lock, so the kill cannot reach a later statement.
    pub async fn cancel(&self) -> bool {
        let running = self.running.lock().await;
        let Some(r) = running.as_ref() else {
            return false;
        };
        r.flags.cancelled.store(true, Ordering::SeqCst);
        r.flags.wake.notify_one();
        self.kill(r.conn_id).await
    }

    async fn kill(&self, conn_id: u32) -> bool {
        let mut slot = self.control.lock().await;
        for _ in 0..2 {
            if slot.is_none() {
                match super::open(&self.server, &self.credentials).await {
                    Ok((conn, route)) => {
                        *slot = Some(Control {
                            conn,
                            _route: route,
                        });
                    }
                    Err(_) => return false,
                }
            }
            let Some(control) = slot.as_mut() else {
                return false;
            };
            let attempt = tokio::time::timeout(
                Duration::from_millis(engine::CONTROL_TIMEOUT_MS),
                control.conn.query_drop(format!("KILL QUERY {conn_id}")),
            )
            .await;
            match attempt {
                Ok(Ok(())) => return true,
                // The server answered: the connection to kill is gone, and this one is fine.
                Ok(Err(mysql_async::Error::Server(_))) => return false,
                _ => *slot = None,
            }
        }
        false
    }

    /// Reads the locks held by connection `id`, on the control connection.
    async fn read_locks(&self, id: u32) -> Option<Vec<LockRow>> {
        let mut slot = self.control.lock().await;
        for _ in 0..2 {
            if slot.is_none() {
                let (conn, route) = super::open(&self.server, &self.credentials).await.ok()?;
                *slot = Some(Control {
                    conn,
                    _route: route,
                });
            }
            let control = slot.as_mut()?;
            let attempt = tokio::time::timeout(
                Duration::from_millis(engine::CONTROL_TIMEOUT_MS),
                account::read_locks(&mut control.conn, id),
            )
            .await;
            match attempt {
                Ok(Ok(rows)) => return Some(rows),
                _ => *slot = None,
            }
        }
        None
    }

    async fn close_control(&self) {
        if let Some(control) = self.control.lock().await.take() {
            let _ = tokio::time::timeout(
                Duration::from_millis(engine::STOP_GRACE_MS),
                control.conn.disconnect(),
            )
            .await;
        }
    }
}

/// Why a job is ending early.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stop {
    Cancel = 1,
    Timeout = 2,
    Abandoned = 3,
    ReceiverGone = 4,
}

fn stop_error(stop: Stop) -> DriverError {
    match stop {
        Stop::Cancel | Stop::Abandoned => {
            DriverError::new(ErrorCode::Cancelled, "The query was cancelled.")
        }
        Stop::ReceiverGone => {
            DriverError::new(ErrorCode::Cancelled, "The result is no longer wanted.")
        }
        Stop::Timeout => DriverError::new(
            ErrorCode::TimedOut,
            "The query took longer than the time allowed and was stopped.",
        ),
    }
}

fn closed() -> DriverError {
    DriverError::new(
        ErrorCode::Disconnected,
        "The database connection is closed.",
    )
    .session_lost()
}

/// Everything one job needs to know about its own life.
struct Ctx {
    id: u64,
    flags: Arc<JobFlags>,
    deadline: Instant,
    started: std::time::Instant,
    sink: Option<mpsc::Sender<DriverEvent>>,
    stop: AtomicU8,
    killed_at: Mutex<Option<Instant>>,
}

impl Ctx {
    fn recorded(&self) -> Option<Stop> {
        match self.stop.load(Ordering::SeqCst) {
            1 => Some(Stop::Cancel),
            2 => Some(Stop::Timeout),
            3 => Some(Stop::Abandoned),
            4 => Some(Stop::ReceiverGone),
            _ => None,
        }
    }

    fn record(&self, stop: Stop) {
        let _ = self
            .stop
            .compare_exchange(0, stop as u8, Ordering::SeqCst, Ordering::SeqCst);
    }

    /// The reason to stop, if there is one. A deadline that has passed counts even when the
    /// statement came back normally, because an interrupted statement can look complete.
    fn pending_stop(&self) -> Option<Stop> {
        if let Some(stop) = self.recorded() {
            return Some(stop);
        }
        let found = if self.flags.cancelled.load(Ordering::SeqCst) {
            Some(Stop::Cancel)
        } else if self.flags.abandoned.load(Ordering::SeqCst) {
            Some(Stop::Abandoned)
        } else if self.sink.as_ref().is_some_and(mpsc::Sender::is_closed) {
            Some(Stop::ReceiverGone)
        } else if Instant::now() >= self.deadline {
            Some(Stop::Timeout)
        } else {
            None
        };
        if let Some(stop) = found {
            self.record(stop);
        }
        found
    }

    fn killed_at(&self) -> Option<Instant> {
        self.killed_at.lock().ok().and_then(|slot| *slot)
    }

    fn mark_killed(&self) {
        if let Ok(mut slot) = self.killed_at.lock() {
            slot.get_or_insert_with(Instant::now);
        }
    }

    async fn sink_closed(&self) {
        match &self.sink {
            Some(sink) => sink.closed().await,
            None => std::future::pending().await,
        }
    }
}

pub(super) struct Worker {
    conn: Option<Conn>,
    _route: LocalRoute,
    shared: Arc<Shared>,
    role: SessionRole,
    database: String,
    expected_uuid: String,
    names: Names,
    rights: Rights,
    lock_list_ok: bool,
    probe: String,
    grace: Duration,
}

type Streamed<'a> = QueryResult<'a, 'static, BinaryProtocol>;

/// Splits rows into batches by count and by weight.
struct Batcher {
    rows: usize,
    bytes: usize,
    batch: Vec<Vec<Cell>>,
    weight: usize,
}

impl Batcher {
    fn new(rows: u32, bytes: usize) -> Self {
        Self {
            rows: usize::try_from(rows).unwrap_or(usize::MAX).max(1),
            bytes,
            batch: Vec::new(),
            weight: 0,
        }
    }

    /// Adds a row. Returns the batch that was full, if any.
    fn push(&mut self, cells: Vec<Cell>, weight: usize) -> Option<Vec<Vec<Cell>>> {
        let full = !self.batch.is_empty()
            && (self.batch.len() >= self.rows || self.weight + weight > self.bytes);
        let out = full.then(|| {
            self.weight = 0;
            std::mem::take(&mut self.batch)
        });
        self.batch.push(cells);
        self.weight += weight;
        out
    }

    fn finish(&mut self) -> Option<Vec<Vec<Cell>>> {
        (!self.batch.is_empty()).then(|| std::mem::take(&mut self.batch))
    }
}

struct Collected {
    columns: Vec<ResultColumn>,
    /// Held back until the checks pass. Empty when rows were streamed.
    held: Vec<Vec<Cell>>,
    emitted: u64,
    truncated: Option<TruncationReason>,
}

impl Worker {
    pub fn new(
        conn: Conn,
        route: LocalRoute,
        shared: Arc<Shared>,
        role: SessionRole,
        established: Established,
    ) -> Self {
        Self {
            conn: Some(conn),
            _route: route,
            shared,
            role,
            database: established.identity.database,
            expected_uuid: established
                .identity
                .fingerprint
                .trim_start_matches("mysql:")
                .to_owned(),
            names: established.names,
            rights: established.rights,
            lock_list_ok: established.lock_list_ok,
            probe: established.probe,
            grace: Duration::from_millis(engine::STOP_GRACE_MS),
        }
    }

    pub async fn run(mut self, mut inbox: mpsc::UnboundedReceiver<Job>) {
        while let Some(job) = inbox.recv().await {
            self.handle(job).await;
        }
        if let Some(conn) = self.conn.take() {
            let _ = tokio::time::timeout(self.grace, conn.disconnect()).await;
        }
        self.shared.close_control().await;
    }

    async fn handle(&mut self, job: Job) {
        match job {
            Job::Verify { id, flags, reply } => {
                let result = match self
                    .start(id, &flags, Duration::from_millis(engine::CONTROL_TIMEOUT_MS), None)
                    .await
                {
                    Err(error) => Err(error),
                    Ok((mut conn, ctx)) => {
                        let outcome = self.preflight(&mut conn, &ctx).await;
                        self.finish(conn, &ctx, outcome).await
                    }
                };
                let _ = reply.send(result);
            }
            Job::Query {
                id,
                flags,
                query,
                sink,
                reply,
            } => {
                let result = match self.start(id, &flags, query.timeout, Some(sink.clone())).await {
                    Err(error) => Err(error),
                    Ok((mut conn, ctx)) => {
                        let outcome = self.query(&mut conn, &ctx, &query, &sink).await;
                        self.finish(conn, &ctx, outcome).await
                    }
                };
                // Release the channel before answering, so a reader sees it close.
                drop(sink);
                let _ = reply.send(result);
            }
            Job::Catalog {
                id,
                flags,
                timeout,
                reply,
            } => {
                let result = match self.start(id, &flags, timeout, None).await {
                    Err(error) => Err(error),
                    Ok((mut conn, ctx)) => {
                        let outcome = self.catalog(&mut conn, &ctx, timeout).await;
                        self.finish(conn, &ctx, outcome).await
                    }
                };
                let _ = reply.send(result);
            }
            Job::Explain {
                id,
                flags,
                sql,
                params,
                scope,
                timeout,
                reply,
            } => {
                let result = match self.start(id, &flags, timeout, None).await {
                    Err(error) => Err(error),
                    Ok((mut conn, ctx)) => {
                        let outcome = self
                            .explain(&mut conn, &ctx, &sql, &params, &scope, timeout)
                            .await;
                        self.finish(conn, &ctx, outcome).await
                    }
                };
                let _ = reply.send(result);
            }
        }
    }

    /// Takes the connection and marks the job as running.
    async fn start(
        &mut self,
        id: u64,
        flags: &Arc<JobFlags>,
        timeout: Duration,
        sink: Option<mpsc::Sender<DriverEvent>>,
    ) -> Result<(Conn, Ctx), DriverError> {
        let conn = self.conn.take().ok_or_else(closed)?;
        if flags.abandoned.load(Ordering::SeqCst) {
            self.conn = Some(conn);
            return Err(stop_error(Stop::Abandoned));
        }
        self.shared.begin(id, conn.id(), Arc::clone(flags)).await;
        let ctx = Ctx {
            id,
            flags: Arc::clone(flags),
            deadline: Instant::now() + timeout,
            started: std::time::Instant::now(),
            sink,
            stop: AtomicU8::new(0),
            killed_at: Mutex::new(None),
        };
        Ok((conn, ctx))
    }

    /// Ends the transaction, leaves an agent connection clean and gives the connection back.
    /// A connection that cannot be cleaned is dropped, and the next job finds the session closed.
    async fn finish<T>(
        &mut self,
        mut conn: Conn,
        ctx: &Ctx,
        outcome: Result<T, DriverError>,
    ) -> Result<T, DriverError> {
        let mut healthy = !outcome.as_ref().is_err_and(|e| e.session_lost);
        if healthy {
            healthy = self.cleanup(&mut conn).await;
        }
        self.shared.finish(ctx.id).await;
        if healthy {
            self.conn = Some(conn);
        } else {
            drop(conn);
        }
        outcome
    }

    async fn cleanup(&self, conn: &mut Conn) -> bool {
        let agent = self.role == SessionRole::AgentReader;
        let work = async {
            conn.query_drop("ROLLBACK").await?;
            conn.query_drop("DO RELEASE_ALL_LOCKS()").await?;
            // An agent session carries nothing to the next query: no user variables, no
            // GET_LOCK, no session settings.
            if agent && !conn.reset().await? {
                return Err(mysql_async::Error::Other("no reset".into()));
            }
            Ok::<(), mysql_async::Error>(())
        };
        matches!(tokio::time::timeout(self.grace, work).await, Ok(Ok(())))
    }

    // ---- driving futures -------------------------------------------------------------------

    /// Kills the job's statement, once, and remembers when.
    async fn kill(&self, ctx: &Ctx) {
        if ctx.killed_at().is_none() {
            self.shared.kill_running(ctx.id).await;
            ctx.mark_killed();
        }
    }

    /// Polls `future`. When the job has to stop, kills the statement and keeps polling for the
    /// server's answer, so the connection is never left in the middle of a protocol exchange.
    /// `None` means the server did not answer within the grace after the kill.
    async fn drive<F: Future>(&self, ctx: &Ctx, future: F) -> Option<F::Output> {
        let mut future = std::pin::pin!(future);
        loop {
            let give_up_at = ctx.killed_at().map(|at| at + self.grace);
            let live = give_up_at.is_none();
            tokio::select! {
                biased;
                () = async {
                    match give_up_at {
                        Some(at) => tokio::time::sleep_until(at).await,
                        None => std::future::pending().await,
                    }
                } => return None,
                () = ctx.flags.wake.notified(), if live => {
                    if let Some(stop) = ctx.pending_stop() {
                        let _ = stop;
                        self.kill(ctx).await;
                    }
                }
                () = ctx.sink_closed(), if live => {
                    ctx.record(Stop::ReceiverGone);
                    self.kill(ctx).await;
                }
                () = tokio::time::sleep_until(ctx.deadline), if live => {
                    ctx.record(Stop::Timeout);
                    self.kill(ctx).await;
                }
                output = &mut future => return Some(output),
            }
        }
    }

    fn gave_up(&self, ctx: &Ctx) -> DriverError {
        match ctx.pending_stop() {
            Some(Stop::Timeout) => DriverError::new(
                ErrorCode::TimedOut,
                "The query took longer than the time allowed and the server did not stop in time, so the connection was closed.",
            ),
            Some(_) => DriverError::new(
                ErrorCode::Cancelled,
                "The query was cancelled, but the server did not stop in time, so the connection was closed.",
            ),
            None => DriverError::new(
                ErrorCode::DatabaseError,
                "The server did not stop the statement in time, so the connection was closed.",
            ),
        }
        .session_lost()
    }

    /// A failure while a stop was pending is that stop, whatever the server said.
    fn failure(&self, ctx: &Ctx, error: &mysql_async::Error, phase: Phase) -> DriverError {
        match ctx.pending_stop() {
            Some(stop) => {
                let mut mapped = stop_error(stop);
                mapped.session_lost = error.is_fatal();
                mapped
            }
            None => map(error, phase),
        }
    }

    /// Runs one step: no new statement once the job has to stop, and every error mapped.
    async fn step<T, F>(&self, ctx: &Ctx, phase: Phase, future: F) -> Result<T, DriverError>
    where
        F: Future<Output = mysql_async::Result<T>>,
    {
        if let Some(stop) = ctx.pending_stop() {
            return Err(stop_error(stop));
        }
        match self.drive(ctx, future).await {
            None => Err(self.gave_up(ctx)),
            Some(Ok(value)) => Ok(value),
            Some(Err(error)) => Err(self.failure(ctx, &error, phase)),
        }
    }

    // ---- shared steps ----------------------------------------------------------------------

    fn settings_sql(timeout: Duration, fresh_statistics: bool) -> String {
        let millis = timeout.as_millis().clamp(1, u128::from(u32::MAX));
        let lock_wait = timeout.as_secs().clamp(1, engine::MAX_LOCK_WAIT_SECS);
        let statistics = if fresh_statistics { "0" } else { "DEFAULT" };
        format!(
            "SET NAMES utf8mb4 COLLATE utf8mb4_0900_ai_ci; \
             SET SESSION sql_mode = '{}', time_zone = '+00:00', max_execution_time = {millis}, \
             lock_wait_timeout = {lock_wait}, innodb_lock_wait_timeout = {lock_wait}, \
             sql_select_limit = DEFAULT, group_concat_max_len = {}, \
             information_schema_stats_expiry = {statistics}, \
             transaction_read_only = ON, autocommit = ON",
            engine::SQL_MODE,
            engine::GROUP_CONCAT_MAX_LEN
        )
    }

    /// The server and the database must still be the ones this session was made for.
    async fn preflight(&self, conn: &mut Conn, ctx: &Ctx) -> Result<(), DriverError> {
        let row: Option<Row> = self
            .step(ctx, Phase::Run, conn.query_first("SELECT @@server_uuid, DATABASE()"))
            .await?;
        let matches = row.is_some_and(|row| {
            rows::text(&row, 0) == self.expected_uuid
                && rows::opt_text(&row, 1).is_some_and(|d| self.names.same(&d, &self.database))
        });
        if matches {
            Ok(())
        } else {
            Err(DriverError::new(
                ErrorCode::IdentityMismatch,
                "This is not the server or database this connection was set up for.",
            )
            .session_lost())
        }
    }

    async fn counters(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
    ) -> Result<BTreeMap<String, u64>, DriverError> {
        let rows: Vec<Row> = self
            .step(
                ctx,
                Phase::Run,
                conn.query("SHOW SESSION STATUS LIKE 'Com\\_%'"),
            )
            .await?;
        Ok(rows
            .iter()
            .filter_map(|row| Some((rows::text(row, 0), rows::opt_uint(row, 1)?)))
            .collect())
    }

    /// Opens the read-only transaction and, when statements are checked, proves the lock list
    /// works by reading the lock list itself.
    async fn begin(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        timeout: Duration,
        fresh_statistics: bool,
        checked: bool,
    ) -> Result<Option<BTreeMap<String, u64>>, DriverError> {
        let settings = Self::settings_sql(timeout, fresh_statistics);
        self.step(ctx, Phase::Run, conn.query_drop(settings)).await?;
        self.preflight(conn, ctx).await?;
        let baseline = if checked {
            // Held until the transaction ends, so the lock list must show it.
            let taken: Option<Option<i64>> = self
                .step(ctx, Phase::Run, conn.query_first(probe_sql(&self.probe)))
                .await?;
            if taken != Some(Some(1)) {
                return Err(locks::Refusal::ListUnavailable.into_error());
            }
            Some(self.counters(conn, ctx).await?)
        } else {
            None
        };
        self.step(ctx, Phase::Run, conn.query_drop("START TRANSACTION READ ONLY")).await?;
        Ok(baseline)
    }

    /// Compares what the statement did with the scope. Reads the lock list and the counters on the
    /// connection that ran it, after it finished.
    async fn verify(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        scope: &ReadScope,
        baseline: &BTreeMap<String, u64>,
    ) -> Result<(), DriverError> {
        if !self.lock_list_ok {
            return Err(locks::Refusal::ListUnavailable.into_error());
        }
        // The checks below must see every row, whatever limit the statement ran under.
        self.step(
            ctx,
            Phase::Run,
            conn.query_drop("SET SESSION sql_select_limit = DEFAULT"),
        )
        .await?;
        // The lock list comes first: reading the counters takes a lock of its own.
        let held: Vec<LockRow> = match self.shared.read_locks(conn.id()).await {
            Some(rows) => rows,
            None => return Err(locks::Refusal::ListUnavailable.into_error()),
        };
        let after = self.counters(conn, ctx).await?;
        locks::judge_counters(baseline, &after).map_err(locks::Refusal::into_error)?;

        let mut views: Option<Vec<String>> = None;
        let mut generated: Option<Vec<GeneratedColumn>> = None;
        loop {
            let facts = Facts {
                database: &self.database,
                probe: &self.probe,
                names: self.names,
                rights: &self.rights,
                views: views.as_deref(),
                generated: generated.as_deref(),
            };
            match locks::judge(&held, scope, &facts) {
                Outcome::Allowed => return Ok(()),
                Outcome::Refused(refusal) => return Err(refusal.into_error()),
                Outcome::NeedViews => {
                    let rows = self
                        .step(
                            ctx,
                            Phase::Run,
                            catalog::fetch(
                                conn,
                                "SELECT TABLE_NAME FROM information_schema.TABLES \
                                 WHERE TABLE_SCHEMA = ? AND TABLE_TYPE = 'VIEW'",
                                &self.database,
                            ),
                        )
                        .await?;
                    views = Some(rows.iter().map(|r| rows::text(r, 0)).collect());
                }
                Outcome::NeedGenerated(_) => {
                    let rows = self
                        .step(
                            ctx,
                            Phase::Run,
                            catalog::fetch(
                                conn,
                                "SELECT TABLE_NAME, COLUMN_NAME, GENERATION_EXPRESSION \
                                 FROM information_schema.COLUMNS \
                                 WHERE TABLE_SCHEMA = ? AND GENERATION_EXPRESSION <> ''",
                                &self.database,
                            ),
                        )
                        .await?;
                    generated = Some(
                        rows.iter()
                            .map(|r| GeneratedColumn {
                                table: rows::text(r, 0),
                                column: rows::text(r, 1),
                                expression: rows::text(r, 2),
                            })
                            .collect(),
                    );
                }
            }
        }
    }

    fn bind(statement: &Statement, params: &[QueryParam]) -> Result<Params, DriverError> {
        let wanted = usize::from(statement.num_params());
        if params.len() < wanted || params.iter().take(wanted).any(|p| p.value.is_none()) {
            return Err(DriverError::new(
                ErrorCode::MissingBinding,
                "Every placeholder needs a value before the query can run.",
            ));
        }
        if params.len() > wanted {
            return Err(DriverError::new(
                ErrorCode::InvalidRequest,
                "More values were given than the statement has placeholders.",
            ));
        }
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

    fn needs_check(&self, scope: &ReadScope) -> bool {
        self.role == SessionRole::AgentReader || !scope.is_open()
    }

    // ---- jobs ------------------------------------------------------------------------------

    async fn catalog(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        timeout: Duration,
    ) -> Result<Vec<CatalogTable>, DriverError> {
        self.begin(conn, ctx, timeout, true, false).await?;
        let tables = self
            .step(ctx, Phase::Run, catalog::load(conn, &self.database))
            .await?;
        match ctx.pending_stop() {
            Some(stop) => Err(stop_error(stop)),
            None => Ok(tables),
        }
    }

    async fn explain(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        sql: &str,
        params: &[QueryParam],
        scope: &ReadScope,
        timeout: Duration,
    ) -> Result<(Vec<ExplainNode>, String), DriverError> {
        let checked = self.needs_check(scope);
        let baseline = self.begin(conn, ctx, timeout, false, checked).await?;
        // The statement itself must prepare on its own and return rows. This keeps anything that
        // is not a read, and anything that only parses after the EXPLAIN prefix, out.
        let own = self
            .step(ctx, Phase::Prepare, conn.prep(sql))
            .await?;
        let returns_rows = !own.columns().is_empty();
        let _ = conn.close(own).await;
        if !returns_rows {
            return Err(DriverError::new(
                ErrorCode::SqlNotReadOnly,
                "Only statements that read and return rows are allowed on this connection.",
            ));
        }
        let statement = self
            .step(
                ctx,
                Phase::Prepare,
                conn.prep(format!("EXPLAIN FORMAT=TREE {sql}")),
            )
            .await?;
        let bound = Self::bind(&statement, params)?;
        let fetched: Result<Vec<Row>, DriverError> = self
            .step(ctx, Phase::Run, conn.exec(&statement, bound))
            .await;
        let _ = conn.close(statement).await;
        let fetched = fetched?;
        if let Some(baseline) = &baseline {
            self.verify(conn, ctx, scope, baseline).await?;
        }
        if let Some(stop) = ctx.pending_stop() {
            return Err(stop_error(stop));
        }
        let raw = fetched
            .first()
            .map(|row| rows::text(row, 0))
            .filter(|text| !text.is_empty())
            .ok_or_else(|| {
                DriverError::new(
                    ErrorCode::DatabaseError,
                    "The server returned no plan for that statement.",
                )
            })?;
        Ok((plan::parse_tree(&raw), raw))
    }

    async fn query(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        query: &ReadQuery,
        sink: &mpsc::Sender<DriverEvent>,
    ) -> Result<QueryStats, DriverError> {
        let checked = self.needs_check(&query.scope);
        let baseline = self
            .begin(conn, ctx, query.timeout, false, checked)
            .await?;
        let statement = self
            .step(ctx, Phase::Prepare, conn.prep(query.sql.as_str()))
            .await?;
        let outcome = self
            .run_statement(conn, ctx, &statement, query, sink, baseline.as_ref())
            .await;
        let _ = conn.close(statement).await;
        outcome
    }

    async fn run_statement(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        statement: &Statement,
        query: &ReadQuery,
        sink: &mpsc::Sender<DriverEvent>,
        baseline: Option<&BTreeMap<String, u64>>,
    ) -> Result<QueryStats, DriverError> {
        if statement.columns().is_empty() {
            return Err(DriverError::new(
                ErrorCode::SqlNotReadOnly,
                "Only statements that read and return rows are allowed on this connection.",
            ));
        }
        // The server names the table behind each output column. A column of a system table is
        // refused before anything runs. This also covers system tables that take no lock.
        for column in statement.columns().iter() {
            let schema = column.schema_str();
            if engine::SYSTEM_SCHEMAS
                .iter()
                .any(|system| super::names::maybe_same(system, &schema))
            {
                return Err(locks::Refusal::Table(format!(
                    "{schema}.{}",
                    column.org_table_str()
                ))
                .into_error());
            }
        }
        let params = Self::bind(statement, &query.params)?;
        // One more row than allowed, so the server stops a large result by itself and the driver
        // can tell a result of exactly the limit from a longer one.
        let limit = format!(
            "SET SESSION sql_select_limit = {}",
            u64::from(query.max_rows) + 1
        );
        self.step(ctx, Phase::Run, conn.query_drop(limit)).await?;
        let collected = {
            let result = self
                .step(ctx, Phase::Run, conn.exec_iter(statement, params))
                .await?;
            self.stream(ctx, result, query, sink, baseline.is_some())
                .await?
        };
        if let Some(baseline) = baseline {
            self.verify(conn, ctx, &query.scope, baseline).await?;
        }
        if let Some(stop) = ctx.pending_stop() {
            return Err(stop_error(stop));
        }
        let Collected {
            columns,
            held,
            emitted,
            truncated,
        } = collected;
        if baseline.is_some() {
            self.emit(ctx, sink, DriverEvent::Columns(columns)).await?;
            let mut batcher = Batcher::new(query.batch_rows, query.batch_bytes);
            for cells in held {
                let weight = cells.iter().map(Cell::weight).sum();
                if let Some(batch) = batcher.push(cells, weight) {
                    self.emit(ctx, sink, DriverEvent::Rows(batch)).await?;
                }
            }
            if let Some(batch) = batcher.finish() {
                self.emit(ctx, sink, DriverEvent::Rows(batch)).await?;
            }
        }
        Ok(QueryStats {
            rows: u32::try_from(emitted).unwrap_or(u32::MAX),
            elapsed: ctx.started.elapsed(),
            truncated,
        })
    }

    /// Hands an event to the consumer, noticing a stop while the consumer is slow.
    async fn emit(
        &self,
        ctx: &Ctx,
        sink: &mpsc::Sender<DriverEvent>,
        event: DriverEvent,
    ) -> Result<(), DriverError> {
        loop {
            if let Some(stop) = ctx.pending_stop() {
                return Err(stop_error(stop));
            }
            tokio::select! {
                biased;
                sent = sink.send(event) => {
                    return sent.map_err(|_| stop_error(Stop::ReceiverGone));
                }
                () = ctx.flags.wake.notified() => {
                    // Not the same event twice: the send above owns it, so a wake-up ends the job.
                    return Err(stop_error(ctx.pending_stop().unwrap_or(Stop::Cancel)));
                }
                () = tokio::time::sleep_until(ctx.deadline) => {
                    ctx.record(Stop::Timeout);
                    return Err(stop_error(Stop::Timeout));
                }
            }
        }
    }

    /// Reads the result set. Rows are held for the checks when `hold`, and streamed otherwise.
    /// Stops at the row and byte limits by killing the statement and draining what is in flight.
    async fn stream(
        &self,
        ctx: &Ctx,
        mut result: Streamed<'_>,
        query: &ReadQuery,
        sink: &mpsc::Sender<DriverEvent>,
        hold: bool,
    ) -> Result<Collected, DriverError> {
        let Some(shape) = result.columns() else {
            return Err(DriverError::new(
                ErrorCode::SqlNotReadOnly,
                "Only statements that read and return rows are allowed on this connection.",
            ));
        };
        let columns: Vec<ResultColumn> = shape
            .iter()
            .enumerate()
            .map(|(index, column)| ResultColumn {
                id: format!("c{index}"),
                name: column.name_str().into_owned(),
                column_type: value::column_type(column),
                database_type: value::type_name(column),
            })
            .collect();
        if !hold {
            self.emit_stop(ctx, &mut result, sink, DriverEvent::Columns(columns.clone()))
                .await?;
        }
        let max_rows = u64::from(query.max_rows);
        let mut batcher = Batcher::new(query.batch_rows, query.batch_bytes);
        let mut held: Vec<Vec<Cell>> = Vec::new();
        let mut emitted = 0_u64;
        let mut total_bytes = 0_usize;
        let mut truncated = None;
        loop {
            if ctx.killed_at().is_some() {
                // The job is stopping: what is still coming is thrown away.
                return self.discard(ctx, result).await;
            }
            let next = match self.drive(ctx, result.next()).await {
                None => return Err(self.gave_up(ctx)),
                Some(next) => next,
            };
            let row = match next {
                Ok(Some(row)) => row,
                Ok(None) => break,
                Err(error) => return Err(self.failure(ctx, &error, Phase::Run)),
            };
            if emitted >= max_rows {
                truncated = Some(TruncationReason::RowLimit);
                self.kill(ctx).await;
                break;
            }
            let cells = convert(&shape, row, query.cell_preview_bytes);
            let weight: usize = cells.iter().map(Cell::weight).sum();
            if total_bytes.saturating_add(weight) > query.max_bytes {
                truncated = Some(TruncationReason::ByteLimit);
                self.kill(ctx).await;
                break;
            }
            total_bytes += weight;
            emitted += 1;
            if hold {
                held.push(cells);
            } else if let Some(batch) = batcher.push(cells, weight) {
                self.emit_stop(ctx, &mut result, sink, DriverEvent::Rows(batch))
                    .await?;
            }
        }
        if truncated.is_some() && !self.drain(ctx, &mut result).await {
            return Err(self.gave_up(ctx));
        }
        if !hold {
            if let Some(batch) = batcher.finish() {
                self.emit_stop(ctx, &mut result, sink, DriverEvent::Rows(batch))
                    .await?;
            }
        }
        drop(result);
        Ok(Collected {
            columns,
            held,
            emitted,
            truncated,
        })
    }

    /// Emits during streaming. A stop kills the statement and drains it before the error returns,
    /// so the connection is clean.
    async fn emit_stop(
        &self,
        ctx: &Ctx,
        result: &mut Streamed<'_>,
        sink: &mpsc::Sender<DriverEvent>,
        event: DriverEvent,
    ) -> Result<(), DriverError> {
        match self.emit(ctx, sink, event).await {
            Ok(()) => Ok(()),
            Err(error) => {
                self.kill(ctx).await;
                if self.drain(ctx, result).await {
                    Err(error)
                } else {
                    Err(self.gave_up(ctx))
                }
            }
        }
    }

    async fn discard(&self, ctx: &Ctx, mut result: Streamed<'_>) -> Result<Collected, DriverError> {
        if self.drain(ctx, &mut result).await {
            Err(ctx
                .pending_stop()
                .map_or_else(|| self.gave_up(ctx), stop_error))
        } else {
            Err(self.gave_up(ctx))
        }
    }

    /// Reads and drops the rest of a result after the statement was killed. False when the server
    /// does not finish within the grace, or the connection broke.
    async fn drain(&self, ctx: &Ctx, result: &mut Streamed<'_>) -> bool {
        loop {
            match self.drive(ctx, result.next()).await {
                None => return false,
                Some(Ok(Some(_))) => {}
                Some(Ok(None)) => return true,
                // A killed statement ends with an error. A broken connection ends with a fatal one.
                Some(Err(error)) => return !error.is_fatal(),
            }
        }
    }
}

fn convert(columns: &[Column], row: Row, preview_bytes: usize) -> Vec<Cell> {
    let values = row.unwrap();
    columns
        .iter()
        .zip(values.iter())
        .map(|(column, value)| value::to_cell(column, value, preview_bytes))
        .collect()
}

#[allow(dead_code, reason = "keeps the contract type in view for the column mapping")]
fn _column_type_is_contract(_: ColumnType) {}
