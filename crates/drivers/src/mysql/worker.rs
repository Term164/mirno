//! The task that owns the connection, and the control connection that stops statements.
//!
//! Views over tables the account cannot read are not available to agents. The server will not
//! explain such a view and holds no lock for it, so the tables a statement touches cannot be
//! checked before it runs. A checked statement that uses one is refused with a sentence that
//! says why and what helps. People's own console is not checked this way.
//!
//! Tables that take no lock (some of the server's own information tables) are not in the lock
//! list, so the plan of `EXPLAIN FORMAT=JSON` is read for them: a table node without the
//! statistics of an engine table refuses the statement. See `plan::only_engine_tables`.
//!
//! A statement that does not prepare leaves no lock, so a checked statement gets one fixed
//! answer for it, except for errors that depend on its text alone.
//!
//! What a client can still measure about a checked statement before it is judged:
//!
//! - `EXPLAIN` opens every table the statement names and takes its locks, and the server also
//!   evaluates constant subqueries and constant tables while it plans. A statement that is then
//!   refused can have kept the server busy, and the time and the load show that. The refusal and
//!   the error that replaces a failure do not depend on the data.
//! - The statement is refused by its locks only after `EXPLAIN` has run, so a refusal for a
//!   table outside the scope takes as long as planning that statement takes.
//! - The control connection is closed whenever a call on it did not finish, and the next call
//!   opens a new one. Callers see that as a short wait.

use super::{
    Established, account,
    catalog::{self, Listed},
    errors::{Phase, ends_connection, map},
    grants::{Rights, Violation},
    guard::engine,
    locks::{self, ColumnRef, Facts, GeneratedColumn, LockRow, Outcome, probe_sql},
    names::Names,
    plan, rows, value,
};
use crate::{
    Credentials, DriverError, DriverEvent, QueryStats, ReadQuery, ReadScope, ServerEndpoint,
    SessionRole, net::LocalRoute,
};
use mirno_contracts::{
    CatalogTable, Cell, ColumnType, ErrorCode, ExplainNode, QueryParam, ResultColumn,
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

type ControlWork<'c, T> =
    std::pin::Pin<Box<dyn Future<Output = mysql_async::Result<T>> + Send + 'c>>;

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
    /// The server this session was made for. Every control connection must reach it.
    expected_uuid: String,
    control: tokio::sync::Mutex<Option<Control>>,
    running: tokio::sync::Mutex<Option<Running>>,
}

impl Shared {
    pub fn new(
        server: ServerEndpoint,
        credentials: Credentials,
        control: (Conn, LocalRoute),
        expected_uuid: String,
    ) -> Arc<Self> {
        Arc::new(Self {
            server,
            credentials,
            expected_uuid,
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
        self.on_control(move |conn| {
            Box::pin(async move { conn.query_drop(format!("KILL QUERY {conn_id}")).await })
        })
        .await
        .is_some()
    }

    /// Runs `work` on the control connection, opening it again once if it is gone. `None` when the
    /// work could not be done in time. The control connection is in autocommit and holds nothing
    /// between calls, and the connection that is judged never sees these statements.
    ///
    /// The connection is taken out of its slot while the work runs and goes back only after a
    /// complete answer. A caller that is dropped, a timeout or a transport error therefore ends
    /// with the connection closed, and the next call opens a new one. A connection that was left
    /// in the middle of an exchange is never used again, so a read cannot be answered with the
    /// result of an earlier one.
    async fn on_control<T, F>(&self, work: F) -> Option<T>
    where
        F: for<'c> Fn(&'c mut Conn) -> ControlWork<'c, T>,
    {
        let mut slot = self.control.lock().await;
        for _ in 0..2 {
            let mut control = match slot.take() {
                Some(control) => control,
                None => {
                    let (mut conn, route) =
                        super::open(&self.server, &self.credentials).await.ok()?;
                    // A new connection can land on another server, behind a balancer or after a
                    // failover. What it says about locks and rights would be about that one.
                    let same = account::server_uuid(&mut conn).await.ok()?;
                    if same != self.expected_uuid {
                        let _ = conn.disconnect().await;
                        return None;
                    }
                    Control {
                        conn,
                        _route: route,
                    }
                }
            };
            let attempt = tokio::time::timeout(
                Duration::from_millis(engine::CONTROL_TIMEOUT_MS),
                work(&mut control.conn),
            )
            .await;
            match attempt {
                Ok(Ok(value)) => {
                    *slot = Some(control);
                    return Some(value);
                }
                // The server answered with an error: the connection is fine, the work is not. Unless
                // the error is the end of the connection, as when it was killed while it was idle.
                Ok(Err(mysql_async::Error::Server(failure))) if !ends_connection(failure.code) => {
                    *slot = Some(control);
                    return None;
                }
                // Anything else leaves the connection in an unknown state. It is dropped here.
                _ => drop(control),
            }
        }
        None
    }

    /// The locks held by connection `id`. The control connection takes the roles of that
    /// connection first, because what it may read depends on them.
    async fn read_locks(&self, id: u32, roles: &str) -> Option<Vec<LockRow>> {
        let roles = roles.to_owned();
        self.on_control(move |conn| {
            let roles = roles.clone();
            Box::pin(async move {
                account::use_roles(conn, &roles).await?;
                account::read_locks(conn, id).await
            })
        })
        .await
    }

    /// The account's rights as they are now, with the roles that are active on the connection that
    /// runs the statement.
    async fn read_rights(&self, active_roles: &str) -> Option<(Rights, Option<Violation>)> {
        let active_roles = active_roles.to_owned();
        self.on_control(move |conn| {
            let active_roles = active_roles.clone();
            Box::pin(async move { account::load_rights(conn, Some(&active_roles)).await })
        })
        .await
    }

    /// How many metadata locks the server has failed to record so far.
    async fn read_lock_loss(&self) -> Option<u64> {
        self.on_control(|conn| Box::pin(account::read_lock_loss(conn)))
            .await?
    }

    /// Runs a list query on the control connection. The list is bounded, and a list that was cut
    /// short is reported as such.
    async fn read_list<T, F>(
        &self,
        sql: &'static str,
        database: &str,
        roles: &str,
        build: F,
    ) -> Option<Listed<T>>
    where
        T: Send + 'static,
        F: Fn(&[mysql_async::Row]) -> T + Send + Sync + Copy + 'static,
    {
        let database = database.to_owned();
        let roles = roles.to_owned();
        self.on_control(move |conn| {
            let database = database.clone();
            let roles = roles.clone();
            Box::pin(async move {
                // The information schema only lists what the connection may see, so the roles
                // must be those of the connection that ran the statement.
                account::use_roles(conn, &roles).await?;
                Ok(match catalog::fetch(conn, sql, &database).await? {
                    Listed::Complete(rows) => Listed::Complete(build(&rows)),
                    Listed::TooMany => Listed::TooMany,
                })
            })
        })
        .await
    }

    async fn read_views(&self, database: &str, roles: &str) -> Option<Listed<Vec<String>>> {
        self.read_list(
            "SELECT TABLE_NAME FROM information_schema.TABLES \
             WHERE TABLE_SCHEMA = ? AND TABLE_TYPE = 'VIEW'",
            database,
            roles,
            |rows| rows.iter().map(|r| rows::text(r, 0)).collect(),
        )
        .await
    }

    async fn read_generated(
        &self,
        database: &str,
        roles: &str,
    ) -> Option<Listed<Vec<GeneratedColumn>>> {
        self.read_list(
            "SELECT TABLE_NAME, COLUMN_NAME, GENERATION_EXPRESSION \
             FROM information_schema.COLUMNS \
             WHERE TABLE_SCHEMA = ? AND GENERATION_EXPRESSION <> ''",
            database,
            roles,
            |rows| {
                rows.iter()
                    .map(|r| GeneratedColumn {
                        table: rows::text(r, 0),
                        column: rows::text(r, 1),
                        expression: rows::text(r, 2),
                    })
                    .collect()
            },
        )
        .await
    }

    async fn read_columns(&self, database: &str, roles: &str) -> Option<Listed<Vec<ColumnRef>>> {
        self.read_list(
            "SELECT TABLE_NAME, COLUMN_NAME FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = ?",
            database,
            roles,
            |rows| {
                rows.iter()
                    .map(|r| ColumnRef {
                        table: rows::text(r, 0),
                        column: rows::text(r, 1),
                    })
                    .collect()
            },
        )
        .await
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

/// What the checks after a statement decided.
enum Verdict {
    Refused(DriverError),
    /// The locks could not be read or judged.
    Unjudged,
}

impl Verdict {
    fn into_error(self) -> DriverError {
        match self {
            Self::Refused(error) => error,
            Self::Unjudged => locks::Refusal::ListUnavailable.into_error(),
        }
    }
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

/// What was true when a checked job began, and what every later check compares with.
struct Baseline {
    /// The statement counters of the connection that runs the statement.
    counters: BTreeMap<String, u64>,
    /// Metadata locks the server had failed to record so far.
    lost: u64,
    /// The roles active on the connection that runs the statement.
    roles: String,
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
                    .start(
                        id,
                        &flags,
                        Duration::from_millis(engine::CONTROL_TIMEOUT_MS),
                        None,
                    )
                    .await
                {
                    Err(error) => Err(error),
                    Ok((mut conn, ctx)) => {
                        let outcome = self.preflight(&mut conn, &ctx).await.map(|_| ());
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
                let result = match self
                    .start(id, &flags, query.timeout, Some(sink.clone()))
                    .await
                {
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
            "{}; SET SESSION max_execution_time = {millis}, \
             lock_wait_timeout = {lock_wait}, innodb_lock_wait_timeout = {lock_wait}, \
             information_schema_stats_expiry = {statistics}, \
             transaction_read_only = ON, autocommit = ON",
            engine::fixed_session_settings(),
        )
    }

    /// The server and the database must still be the ones this session was made for. Returns the
    /// roles that are active on this connection, read in the same statement.
    async fn preflight(&self, conn: &mut Conn, ctx: &Ctx) -> Result<String, DriverError> {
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

    async fn counters(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
    ) -> Result<BTreeMap<String, u64>, DriverError> {
        self.step(ctx, Phase::Run, account::read_counters(conn))
            .await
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
    ) -> Result<Option<Baseline>, DriverError> {
        let settings = Self::settings_sql(timeout, fresh_statistics);
        self.step(ctx, Phase::Run, conn.query_drop(settings))
            .await?;
        let roles = self.preflight(conn, ctx).await?;
        let baseline = if checked {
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
                .ok_or_else(|| locks::Refusal::ListUnavailable.into_error())?;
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
    async fn judge_locks(
        &self,
        id: u32,
        scope: &ReadScope,
        base: &Baseline,
    ) -> Result<Rights, Verdict> {
        if !self.lock_list_ok {
            return Err(Verdict::Unjudged);
        }
        let held = self
            .shared
            .read_locks(id, &base.roles)
            .await
            .ok_or(Verdict::Unjudged)?;
        // Read after the lock list: a lock that was lost before this point is not in the list.
        let lost = self
            .shared
            .read_lock_loss()
            .await
            .ok_or(Verdict::Unjudged)?;
        locks::judge_lock_loss(base.lost, lost)
            .map_err(|refusal| Verdict::Refused(refusal.into_error()))?;
        let (rights, violation) = self
            .shared
            .read_rights(&base.roles)
            .await
            .ok_or(Verdict::Unjudged)?;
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
                        Some(Listed::Complete(found)) => Some(found),
                        Some(Listed::TooMany) => return Err(too_many()),
                        None => return Err(Verdict::Unjudged),
                    };
                }
                Outcome::NeedGenerated(_) => {
                    generated = match self
                        .shared
                        .read_generated(&self.database, &base.roles)
                        .await
                    {
                        Some(Listed::Complete(found)) => Some(found),
                        Some(Listed::TooMany) => return Err(too_many()),
                        None => return Err(Verdict::Unjudged),
                    };
                }
                Outcome::NeedColumns => {
                    columns = match self.shared.read_columns(&self.database, &base.roles).await {
                        Some(Listed::Complete(found)) => Some(found),
                        Some(Listed::TooMany) => return Err(too_many()),
                        None => return Err(Verdict::Unjudged),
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
    async fn precheck(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        sql: &str,
        params: &[QueryParam],
        scope: &ReadScope,
        base: &Baseline,
    ) -> Result<(Rights, u64), DriverError> {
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
            Some(Err(mysql_async::Error::Server(failure)))
                if matches!(failure.code, 1064 | 1235 | 1295) =>
            {
                return Err(locks::Refusal::NotARead.into_error());
            }
            // The server will not explain a view over tables the account cannot read, and holds
            // no lock for it, so the tables it touches cannot be checked.
            Some(Err(mysql_async::Error::Server(failure))) if failure.code == 1345 => {
                return Err(locks::Refusal::UnreadableView.into_error());
            }
            Some(Err(error)) => {
                return Err(match ctx.pending_stop() {
                    Some(stop) => stop_error(stop),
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
                    return Err(stop_error(stop));
                }
                return Err(match self.judge_locks(conn.id(), scope, base).await {
                    Err(Verdict::Refused(refusal)) => refusal,
                    Ok(_) if !error.is_fatal() => locks::Refusal::PlanNotProven.into_error(),
                    Ok(_) | Err(Verdict::Unjudged) => fixed(error.is_fatal()),
                });
            }
        };
        let rights = self
            .judge_locks(conn.id(), scope, base)
            .await
            .map_err(Verdict::into_error)?;
        if !plan.as_deref().is_some_and(plan::only_engine_tables) {
            return Err(locks::Refusal::PlanNotProven.into_error());
        }
        Ok((rights, locks::PRECHECK_SELECTS))
    }

    /// Compares what the statement did with the scope. Reads the lock list on the control
    /// connection and the counters on the connection that ran it, after it finished. `before` are
    /// the rights the statement was allowed under, and they must be the rights it ran under.
    async fn verify(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        scope: &ReadScope,
        base: &Baseline,
        before: &Rights,
        own_selects: u64,
    ) -> Result<(), DriverError> {
        // The lock list comes first: reading the counters takes a lock of its own.
        let now = self
            .judge_locks(conn.id(), scope, base)
            .await
            .map_err(Verdict::into_error)?;
        if &now != before {
            return Err(locks::Refusal::RightsChanged.into_error());
        }
        let after = self.counters(conn, ctx).await?;
        locks::judge_counters(&base.counters, &after, own_selects)
            .map_err(locks::Refusal::into_error)
    }

    /// A checked statement that failed or timed out says nothing about tables outside the scope.
    /// What its locks say is judged first: a refusal replaces the error, and locks that cannot be
    /// judged give one fixed error. Only a statement whose locks are inside the scope reports why
    /// it failed.
    async fn mask_failure(
        &self,
        conn: &Conn,
        scope: &ReadScope,
        base: &Baseline,
        error: DriverError,
    ) -> DriverError {
        if error.session_lost || error.code == ErrorCode::Cancelled {
            return error;
        }
        match self.judge_locks(conn.id(), scope, base).await {
            Ok(_) => error,
            Err(Verdict::Refused(refusal)) => refusal,
            Err(Verdict::Unjudged) => DriverError::new(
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
    async fn prepare(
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
        let listed = self
            .step(ctx, Phase::Run, catalog::load(conn, &self.database))
            .await?;
        if let Some(stop) = ctx.pending_stop() {
            return Err(stop_error(stop));
        }
        match listed {
            Listed::Complete(tables) => Ok(tables),
            Listed::TooMany => Err(DriverError::new(
                ErrorCode::DatabaseError,
                "This database has more tables and columns than Mirno lists.",
            )),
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
        let own = self.prepare(conn, ctx, sql, scope).await?;
        let returns_rows = !own.columns().is_empty();
        let _ = conn.close(own).await;
        if !returns_rows {
            return Err(DriverError::new(
                ErrorCode::SqlNotReadOnly,
                "Only statements that read and return rows are allowed on this connection.",
            ));
        }
        let statement = self
            .prepare(conn, ctx, &format!("EXPLAIN FORMAT=TREE {sql}"), scope)
            .await?;
        let checks = match &baseline {
            Some(base) => match self.precheck(conn, ctx, sql, params, scope, base).await {
                Ok(found) => Some(found),
                Err(error) => {
                    let _ = conn.close(statement).await;
                    return Err(self.mask_failure(conn, scope, base, error).await);
                }
            },
            None => None,
        };
        let bound = Self::bind(&statement, params)?;
        let fetched: Result<Vec<Row>, DriverError> = self
            .step(ctx, Phase::Run, conn.exec(&statement, bound))
            .await;
        let _ = conn.close(statement).await;
        let fetched = match (fetched, &baseline) {
            (Ok(fetched), _) => fetched,
            (Err(error), Some(base)) => {
                return Err(self.mask_failure(conn, scope, base, error).await);
            }
            (Err(error), None) => return Err(error),
        };
        if let (Some(base), Some((rights, own_selects))) = (&baseline, &checks) {
            self.verify(conn, ctx, scope, base, rights, *own_selects)
                .await?;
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
        let baseline = self.begin(conn, ctx, query.timeout, false, checked).await?;
        let statement = self
            .prepare(conn, ctx, query.sql.as_str(), &query.scope)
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
        baseline: Option<&Baseline>,
    ) -> Result<QueryStats, DriverError> {
        let Some(base) = baseline else {
            return self.execute(conn, ctx, statement, query, sink, None).await;
        };
        let (rights, own_selects) = match self
            .precheck(conn, ctx, &query.sql, &query.params, &query.scope, base)
            .await
        {
            Ok(found) => found,
            Err(error) => return Err(self.mask_failure(conn, &query.scope, base, error).await),
        };
        self.execute(
            conn,
            ctx,
            statement,
            query,
            sink,
            Some((base, &rights, own_selects)),
        )
        .await
    }

    async fn execute(
        &self,
        conn: &mut Conn,
        ctx: &Ctx,
        statement: &Statement,
        query: &ReadQuery,
        sink: &mpsc::Sender<DriverEvent>,
        checks: Option<(&Baseline, &Rights, u64)>,
    ) -> Result<QueryStats, DriverError> {
        let baseline = checks.map(|(baseline, _, _)| baseline);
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
                return Err(
                    locks::Refusal::Table(format!("{schema}.{}", column.org_table_str()))
                        .into_error(),
                );
            }
        }
        let params = Self::bind(statement, &query.params)?;
        // One more row than allowed, so the server stops a large result by itself and the driver
        // can tell a result of exactly the limit from a longer one.
        let limit = format!(
            "SET SESSION sql_select_limit = {}",
            u64::from(query.max_rows) + 1
        );
        let ran = async {
            self.step(ctx, Phase::Run, conn.query_drop(limit)).await?;
            let result = self
                .step(ctx, Phase::Run, conn.exec_iter(statement, params))
                .await?;
            self.stream(ctx, result, query, sink, baseline.is_some())
                .await
        }
        .await;
        let collected = match ran {
            Ok(collected) => collected,
            // A failed statement is judged by its locks before its error is shown.
            Err(error) => {
                return Err(match baseline {
                    Some(base) => self.mask_failure(conn, &query.scope, base, error).await,
                    None => error,
                });
            }
        };
        if let Some((baseline, rights, own_selects)) = checks {
            self.verify(conn, ctx, &query.scope, baseline, rights, own_selects)
                .await?;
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
        if let Some(stop) = ctx.pending_stop() {
            return Err(stop_error(stop));
        }
        tokio::select! {
            biased;
            sent = sink.send(event) => sent.map_err(|_| stop_error(Stop::ReceiverGone)),
            // The send owns the event, so a wake-up ends the job.
            () = ctx.flags.wake.notified() => {
                Err(stop_error(ctx.pending_stop().unwrap_or(Stop::Cancel)))
            }
            () = tokio::time::sleep_until(ctx.deadline) => {
                ctx.record(Stop::Timeout);
                Err(stop_error(Stop::Timeout))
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
            self.emit_stop(
                ctx,
                &mut result,
                sink,
                DriverEvent::Columns(columns.clone()),
            )
            .await?;
        }
        let max_rows = u64::from(query.max_rows);
        let mut batcher = Batcher::new(query.batch_rows, query.batch_bytes);
        let mut held: Vec<Vec<Cell>> = Vec::new();
        let mut emitted = 0_u64;
        let mut total_bytes = 0_usize;
        let mut truncated = None;
        let mut cut_at = None;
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
                cut_at = Some(self.cut(ctx).await);
                break;
            }
            let cells = convert(&shape, row, query.cell_preview_bytes);
            let weight: usize = cells.iter().map(Cell::weight).sum();
            if total_bytes.saturating_add(weight) > query.max_bytes {
                truncated = Some(TruncationReason::ByteLimit);
                cut_at = Some(self.cut(ctx).await);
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
        if let Some(cut_at) = cut_at
            && !self.drain_cut(ctx, &mut result, cut_at).await
        {
            return Err(self.gave_up(ctx));
        }
        if !hold && let Some(batch) = batcher.finish() {
            self.emit_stop(ctx, &mut result, sink, DriverEvent::Rows(batch))
                .await?;
        }
        drop(result);
        Ok(Collected {
            columns,
            held,
            emitted,
            truncated,
        })
    }

    /// The result reached its row or byte limit. The statement is killed so the server stops
    /// producing rows, and what is still in flight is read and dropped. This is how a result is
    /// cut and not a stop of the job: it starts no stop clock, so the checks that follow are not
    /// held to the time the server takes to stop. Returns when the kill was answered.
    async fn cut(&self, ctx: &Ctx) -> Instant {
        self.shared.kill_running(ctx.id).await;
        Instant::now()
    }

    /// Reads and drops the rest of a result that was cut, for as long as the grace allows after
    /// the cut. False when the server does not finish in that time, or the connection broke, or
    /// the job was stopped meanwhile and the server did not stop in time.
    async fn drain_cut(&self, ctx: &Ctx, result: &mut Streamed<'_>, cut_at: Instant) -> bool {
        let until = cut_at + self.grace;
        loop {
            match tokio::time::timeout_at(until, self.drive(ctx, result.next())).await {
                Err(_) | Ok(None) => return false,
                Ok(Some(Ok(Some(_)))) => {}
                Ok(Some(Ok(None))) => return true,
                Ok(Some(Err(error))) => return !error.is_fatal(),
            }
        }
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

#[allow(
    dead_code,
    reason = "keeps the contract type in view for the column mapping"
)]
fn _column_type_is_contract(_: ColumnType) {}
