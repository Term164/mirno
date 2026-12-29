//! Runs a prepared read, streams its rows and owns its one terminal event.

use super::{AckTracker, CancelReason, Prepared, Recheck, Registered, at, role_of, wait_cancel};
use crate::{
    Service,
    access::Authorization,
    audit::{Audit, AuditKind, Outcome, millis},
    results::ResultMeta,
    runtime::{Lease, Pin, Place},
    util::{Guard, stamp},
};
use mirno_contracts::{
    Actor, ArtifactId, ErrorCode, NextAction, QueryEvent, QueryId, QueryParam, ResultColumn,
    ResultId, ResultSummary, ServiceError, ThreadId, defaults::QueryBudget,
};
use mirno_drivers::{
    CancelHandle, DriverError, DriverEvent, LongValues, QueryStats, ReadQuery, SessionRole,
};
use std::{collections::BTreeMap, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::JoinHandle,
    time::Instant,
};

#[derive(Debug, Clone)]
pub(crate) enum Terminal {
    Finished(ResultSummary),
    Cancelled { confirmed: bool },
    Failed(ServiceError),
}

pub(crate) struct QueryDone {
    pub terminal: Terminal,
}

pub(crate) struct QueryHandle {
    pub query_id: QueryId,
    pub done: oneshot::Receiver<QueryDone>,
}

/// A read to start. One without an `artifact` is for the service itself: the window hears nothing
/// of it, and the caller takes the rows once it has ended.
pub(crate) struct Launch {
    pub actor: Actor,
    pub request_id: String,
    pub prepared: Prepared,
    pub sql: String,
    pub params: Vec<QueryParam>,
    pub artifact: Option<(ArtifactId, u32)>,
    pub thread: Option<ThreadId>,
    pub budget: QueryBudget,
}

impl QueryHandle {
    /// Waits for the end of the query and gives what it returned.
    pub(crate) async fn finished(self) -> Result<ResultSummary, ServiceError> {
        let done = self.done.await.map_err(|_| {
            ServiceError::new(ErrorCode::Internal, "The query stopped unexpectedly.")
        })?;
        match done.terminal {
            Terminal::Finished(summary) => Ok(summary),
            Terminal::Cancelled { .. } => Err(ServiceError::new(
                ErrorCode::Cancelled,
                "The query was stopped.",
            )),
            Terminal::Failed(error) => Err(error),
        }
    }
}

/// What the window was told about a running query so far.
#[derive(Default)]
struct Delivered {
    columns: Vec<ResultColumn>,
    pages: u32,
    rows: u32,
}

/// A query that is being ended early.
struct Stop {
    reason: CancelReason,
    /// Whether the engine said it stopped the statement.
    confirmed: bool,
    /// How long the engine has to come back.
    until: Instant,
}

type EngineAnswer = (Result<QueryStats, DriverError>, Lease);

/// The engine's work for one query. It runs in a task of its own, which owns the session.
struct Engine {
    worker: JoinHandle<EngineAnswer>,
    events: mpsc::Receiver<DriverEvent>,
    cancel: Arc<dyn CancelHandle>,
}

impl Engine {
    fn start(mut lease: Lease, query: ReadQuery, window: usize) -> Self {
        let cancel = lease.session().cancel_handle();
        let (sink, events) = mpsc::channel(window);
        let worker = tokio::spawn(async move {
            let result = lease.session().query(query, sink).await;
            (result, lease)
        });
        Self {
            worker,
            events,
            cancel,
        }
    }
}

/// Where a running query stands while the loop waits on it.
struct Pump {
    window: usize,
    ack_timeout: Duration,
    /// How long the engine has to come back after it was told to stop.
    grace: Duration,
    deadline: Instant,
    /// When the access behind the query ends, by the wall clock or by its own deadline.
    access_ends: Option<Instant>,
    answer: Option<Result<(QueryStats, Lease), DriverError>>,
    more_events: bool,
    sent: Delivered,
    stop: Option<Stop>,
    /// Since when the window has not acknowledged, while the engine waits for it.
    stalled_since: Option<Instant>,
}

impl Pump {
    fn new(service: &Service, ctx: &QueryCtx, query: &ReadQuery) -> Self {
        let grace = Duration::from_millis(service.limits.metadata.timeout_ms);
        Self {
            window: service.limits.batch.unacknowledged_window.max(1),
            ack_timeout: Duration::from_millis(service.limits.batch.acknowledge_timeout_ms),
            grace,
            deadline: Instant::now() + query.timeout + grace,
            access_ends: service.access_ends(&ctx.launch.prepared.auth),
            answer: None,
            more_events: true,
            sent: Delivered::default(),
            stop: None,
            stalled_since: None,
        }
    }

    /// The engine answered and everything it sent was taken.
    fn is_done(&self) -> bool {
        self.answer.is_some() && !self.more_events
    }
}

struct QueryCtx {
    launch: Launch,
    query_id: QueryId,
    result_id: ResultId,
    role: SessionRole,
    budget: QueryBudget,
    service_consumes: bool,
    acks: Arc<AckTracker>,
    cancel: watch::Receiver<Option<CancelReason>>,
}

fn cancelled_terminal(reason: CancelReason, confirmed: bool) -> Terminal {
    match reason {
        CancelReason::User | CancelReason::Shutdown | CancelReason::NoListener => {
            Terminal::Cancelled { confirmed }
        }
        CancelReason::Revoked => Terminal::Failed(ServiceError::new(
            ErrorCode::PermissionDenied,
            "Access ended while the query ran.",
        )),
        CancelReason::Reconfigured => Terminal::Failed(
            ServiceError::new(
                ErrorCode::TargetChanged,
                "The connection was changed while the query ran, so the query was stopped.",
            )
            .with_action(NextAction::CopyToCurrentRevision),
        ),
        CancelReason::Disconnected => Terminal::Failed(
            ServiceError::new(
                ErrorCode::Disconnected,
                "The connection was disconnected, so the query was stopped.",
            )
            .with_action(NextAction::Reconnect),
        ),
        CancelReason::Stalled => Terminal::Failed(
            ServiceError::new(
                ErrorCode::ConsumerStalled,
                "The window stopped receiving rows, so the query was stopped.",
            )
            .with_action(NextAction::Retry),
        ),
        CancelReason::Deadline => Terminal::Failed(
            ServiceError::new(
                ErrorCode::TimedOut,
                "The query ran out of time and was stopped.",
            )
            .with_action(NextAction::Retry),
        ),
    }
}

/// The engine's own task ended without an answer, so its session cannot be used again.
fn engine_stopped(join: &tokio::task::JoinError) -> DriverError {
    tracing::error!(panicked = join.is_panic(), "engine task ended abnormally");
    DriverError::new(
        ErrorCode::Internal,
        "The query stopped unexpectedly. Nothing was changed.",
    )
    .session_lost()
}

impl Service {
    /// Starts the query and returns at once. Exactly one terminal event follows.
    pub(crate) fn launch(self: &Arc<Self>, launch: Launch) -> QueryHandle {
        let Registered { id, cancel, acks } =
            self.register_query(&launch.prepared, &launch.actor, launch.thread.clone());
        let ctx = Arc::new(QueryCtx {
            query_id: id.clone(),
            result_id: ResultId::generate(),
            role: role_of(&launch.actor),
            budget: launch.budget,
            service_consumes: launch.artifact.is_none() || !matches!(launch.actor, Actor::Person),
            acks,
            cancel,
            launch,
        });
        let (done_tx, done_rx) = oneshot::channel();
        let service = Arc::clone(self);
        tokio::spawn(async move {
            service.supervise(ctx, done_tx).await;
        });
        QueryHandle {
            query_id: id,
            done: done_rx,
        }
    }

    /// Owns the terminal event. The query body runs in its own task so a panic still ends here.
    async fn supervise(self: &Arc<Self>, ctx: Arc<QueryCtx>, done: oneshot::Sender<QueryDone>) {
        let started = Instant::now();
        let body = tokio::spawn({
            let service = Arc::clone(self);
            let ctx = Arc::clone(&ctx);
            async move { service.run_query(&ctx).await }
        });
        let terminal = match body.await {
            Ok(terminal) => terminal,
            Err(join) => {
                tracing::error!(panicked = join.is_panic(), "query task ended abnormally");
                Terminal::Failed(ServiceError::new(
                    ErrorCode::Internal,
                    "The query stopped unexpectedly. Nothing was changed.",
                ))
            }
        };
        let elapsed = started.elapsed();
        let launch = &ctx.launch;
        let mut rows = None;
        let outcome = match &terminal {
            Terminal::Finished(summary) => {
                rows = Some(summary.rows);
                self.keep_summary(&ctx, summary).await;
                Outcome::Finished {
                    truncated: summary.truncated.is_some(),
                }
            }
            Terminal::Cancelled { confirmed } => Outcome::Cancelled {
                confirmed: *confirmed,
            },
            Terminal::Failed(error) => Outcome::Failed(error.code),
        };
        self.record(Audit {
            kind: AuditKind::Query,
            actor: &launch.actor,
            rt: Some(&launch.prepared.rt),
            request_id: &launch.request_id,
            allowed_by: launch.prepared.auth.by.clone(),
            elapsed,
            rows,
            outcome,
        })
        .await;
        self.queries.remove(&ctx.query_id);
        let event = match &terminal {
            Terminal::Finished(summary) => QueryEvent::Finished {
                query_id: ctx.query_id.clone(),
                summary: summary.clone(),
            },
            Terminal::Cancelled { confirmed } => QueryEvent::Cancelled {
                query_id: ctx.query_id.clone(),
                confirmed: *confirmed,
            },
            Terminal::Failed(error) => QueryEvent::Failed {
                query_id: ctx.query_id.clone(),
                error: error.clone(),
            },
        };
        self.tell(&ctx, event).await;
        if let Some((artifact, _)) = &launch.artifact {
            // The query has ended either way. A tab that cannot be read shows it on the next load.
            let _ = self.reload_artifact(artifact).await;
        }
        let _ = done.send(QueryDone { terminal });
    }

    /// Tells the window about a query of one of its tabs.
    async fn tell(&self, ctx: &QueryCtx, event: QueryEvent) {
        if ctx.launch.artifact.is_some() {
            self.publish_query(event).await;
        }
    }

    /// Remembers what a finished query returned, in memory and with its tab.
    async fn keep_summary(&self, ctx: &QueryCtx, summary: &ResultSummary) {
        self.results.finish(&ctx.result_id, summary.clone());
        let Some((artifact, version)) = ctx.launch.artifact.clone() else {
            return;
        };
        let summary = summary.clone();
        let stored = self
            .store
            .call_patiently(self.record_patience(), move |db| {
                db.set_version_result(&artifact, version, &summary)
            })
            .await;
        if let Err(error) = stored {
            tracing::warn!(error = %error, "result summary could not be stored");
        }
    }

    /// Waits for a place and a session, and checks once more that the query may still run on it.
    async fn ready_session(
        &self,
        ctx: &QueryCtx,
        cancel: &mut watch::Receiver<Option<CancelReason>>,
    ) -> Result<(Place, Lease), Terminal> {
        let launch = &ctx.launch;
        let rt = &launch.prepared.rt;
        let place = tokio::select! {
            place = rt.place(ctx.role) => place,
            reason = wait_cancel(cancel) => return Err(cancelled_terminal(reason, true)),
        }
        .map_err(Terminal::Failed)?;

        // The wait for a place can be long. Look again before touching the database.
        self.recheck(&launch.prepared, &launch.actor)
            .await
            .map_err(|failed| {
                Terminal::Failed(match failed {
                    Recheck::Outdated => rt.retired_error(),
                    Recheck::Refused(error) => error,
                })
            })?;

        let pin = match &launch.artifact {
            Some((artifact, _)) => Pin::Tab(artifact.clone()),
            None => Pin::Following,
        };
        let mut lease = tokio::select! {
            lease = self.lease(rt, ctx.role, Some(pin)) => lease,
            reason = wait_cancel(cancel) => return Err(cancelled_terminal(reason, true)),
        }
        .map_err(Terminal::Failed)?;

        let expected = rt.expected_identity.guard().clone();
        if expected.is_some_and(|e| e != lease.session().identity().fingerprint) {
            return Err(Terminal::Failed(
                ServiceError::new(
                    ErrorCode::IdentityMismatch,
                    format!(
                        "{} is no longer the database Mirno connected to before. Execution is blocked.",
                        rt.name()
                    ),
                )
                .with_action(NextAction::OpenConnectionSettings),
            ));
        }

        // The last look before the engine starts. A change from here on cancels the query,
        // because the sweep that follows a replacement reaches every registered query.
        if rt.is_retired() {
            return Err(Terminal::Failed(rt.retired_error()));
        }
        // What an agent may read was decided on the tables of the older copy.
        if ctx.role == SessionRole::AgentReader && rt.copies() != launch.prepared.copies {
            return Err(Terminal::Failed(rt.replaced_error()));
        }
        Ok((place, lease))
    }

    /// Stores one answer of the engine and tells the window. False when nobody is listening.
    async fn deliver(&self, ctx: &QueryCtx, sent: &mut Delivered, event: DriverEvent) -> bool {
        let launch = &ctx.launch;
        match event {
            DriverEvent::Columns(columns) => {
                sent.columns.clone_from(&columns);
                self.results.begin(ResultMeta {
                    result_id: ctx.result_id.clone(),
                    owner: launch.actor.clone(),
                    grant_ids: launch.prepared.auth.grant_ids().to_vec(),
                    target: launch.prepared.target.clone(),
                    tables: launch.prepared.tables.clone(),
                    sql: launch.sql.clone(),
                    columns: columns.clone(),
                    artifact: launch.artifact.clone(),
                    pages: BTreeMap::new(),
                    summary: None,
                });
                self.tell(
                    ctx,
                    QueryEvent::Started {
                        query_id: ctx.query_id.clone(),
                        artifact_id: launch.artifact.as_ref().map(|(a, _)| a.clone()),
                        version: launch.artifact.as_ref().map(|(_, v)| *v),
                        target: launch.prepared.target.clone(),
                        columns,
                        result_id: ctx.result_id.clone(),
                    },
                )
                .await;
                true
            }
            DriverEvent::Rows(batch) => {
                let count = u32::try_from(batch.rows.len()).unwrap_or(u32::MAX);
                let sequence = sent.pages;
                self.results
                    .put_page(&ctx.result_id, sequence, sent.rows, batch);
                ctx.acks.mark_sent();
                sent.pages += 1;
                sent.rows = sent.rows.saturating_add(count);
                self.tell(
                    ctx,
                    QueryEvent::Batch {
                        query_id: ctx.query_id.clone(),
                        sequence,
                        page_id: format!("{}:{sequence}", ctx.result_id),
                        rows: count,
                    },
                )
                .await;
                if ctx.service_consumes {
                    let _ = ctx.acks.acknowledge(sequence);
                    return true;
                }
                self.hub.has_listener()
            }
        }
    }

    fn read_query(&self, ctx: &QueryCtx) -> ReadQuery {
        ReadQuery {
            sql: ctx.launch.sql.clone(),
            params: ctx.launch.params.clone(),
            timeout: Duration::from_millis(ctx.budget.timeout_ms),
            max_rows: ctx.budget.max_rows,
            max_bytes: ctx.budget.max_bytes,
            batch_rows: self.limits.batch.max_rows,
            batch_bytes: self.limits.batch.max_bytes,
            cell_preview_bytes: self.limits.cell_preview_bytes,
            long_values: self.long_values(&ctx.launch.actor),
            scope: ctx.launch.prepared.scope.clone(),
            names: Some(ctx.launch.prepared.names.clone()),
        }
    }

    /// Long values are kept for the window. A paired program has no way to ask for them.
    fn long_values(&self, actor: &Actor) -> LongValues {
        if actor.client_id().is_some() {
            return LongValues::default();
        }
        LongValues {
            value_max_bytes: self.limits.long_values.value_max_bytes,
            total_max_bytes: self.limits.long_values.result_max_bytes,
        }
    }

    /// When the access behind this query ends, by the wall clock or by its own deadline.
    pub(crate) fn access_ends(&self, auth: &Authorization) -> Option<Instant> {
        let wall = auth.expires_at.map(|end| {
            Instant::now() + (end - self.clock.now()).to_std().unwrap_or(Duration::ZERO)
        });
        wall.into_iter().chain(auth.deadline).min()
    }

    async fn run_query(self: &Arc<Self>, ctx: &QueryCtx) -> Terminal {
        let mut cancel = ctx.cancel.clone();
        let (permit, lease) = match self.ready_session(ctx, &mut cancel).await {
            Ok(ready) => ready,
            Err(terminal) => return terminal,
        };
        let query = self.read_query(ctx);
        let mut pump = Pump::new(self, ctx, &query);
        let mut engine =
            Engine::start(lease, query, self.limits.batch.unacknowledged_window.max(1));
        while !pump.is_done() && self.step(ctx, &mut pump, &mut engine, &mut cancel).await {}

        let ended = pump.answer.is_some();
        if !ended {
            // The engine did not stop in time. The session is discarded with the worker, and the
            // permit is held until the worker ends so stuck work cannot pile up.
            tokio::spawn(async move {
                let _ = engine.worker.await;
                drop(permit);
            });
        }
        self.terminal_of(ctx, pump)
    }

    /// What the query came to, once the engine answered or the wait for it ended.
    fn terminal_of(&self, ctx: &QueryCtx, pump: Pump) -> Terminal {
        let ended = pump.answer.is_some();
        if let Some(stop) = pump.stop {
            return cancelled_terminal(stop.reason, stop.confirmed && ended);
        }
        match pump.answer {
            Some(Ok((stats, lease))) => {
                lease.release();
                Terminal::Finished(self.summary(ctx, pump.sent, &stats))
            }
            Some(Err(error)) => Terminal::Failed(error.into()),
            None => Terminal::Failed(ServiceError::new(
                ErrorCode::Internal,
                "The query ended without an answer.",
            )),
        }
    }

    /// Waits for the next thing that matters and deals with it. False when the engine did not
    /// stop in the time it was given, so waiting for it is over.
    async fn step(
        &self,
        ctx: &QueryCtx,
        pump: &mut Pump,
        engine: &mut Engine,
        cancel: &mut watch::Receiver<Option<CancelReason>>,
    ) -> bool {
        let running = pump.stop.is_none();
        let full = running && !ctx.service_consumes && ctx.acks.unacknowledged() >= pump.window;
        pump.stalled_since = full.then(|| pump.stalled_since.unwrap_or_else(Instant::now));
        let wake_at = pump.stop.as_ref().map_or(pump.deadline, |stop| stop.until);
        // Every branch that ends the query early only says why.
        let why = tokio::select! {
            biased;
            joined = &mut engine.worker, if pump.answer.is_none() => {
                pump.answer = Some(match joined {
                    Ok((result, lease)) => result.map(|stats| (stats, lease)),
                    Err(join) => Err(engine_stopped(&join)),
                });
                None
            }
            () = at(pump.access_ends), if running => Some(CancelReason::Revoked),
            why = wait_cancel(cancel), if running => Some(why),
            event = engine.events.recv(), if pump.more_events && !full => match event {
                None => {
                    pump.more_events = false;
                    None
                }
                Some(event) if running => (!self.deliver(ctx, &mut pump.sent, event).await)
                    .then_some(CancelReason::NoListener),
                Some(_) => None,
            },
            () = ctx.acks.notify.notified(), if full => None,
            () = at(pump.stalled_since.map(|since| since + pump.ack_timeout)), if full => {
                Some(CancelReason::Stalled)
            }
            () = tokio::time::sleep_until(wake_at) => {
                if let Some(stop) = &mut pump.stop {
                    stop.confirmed = false;
                    return false;
                }
                Some(CancelReason::Deadline)
            }
        };
        if let Some(reason) = why {
            pump.stop = Some(Stop {
                reason,
                confirmed: engine.cancel.cancel().await,
                until: Instant::now() + pump.grace,
            });
        }
        true
    }

    fn summary(&self, ctx: &QueryCtx, sent: Delivered, stats: &QueryStats) -> ResultSummary {
        ResultSummary {
            result_id: ctx.result_id.clone(),
            target: ctx.launch.prepared.target.clone(),
            columns: sent.columns,
            rows: stats.rows,
            pages: sent.pages,
            elapsed_ms: millis(stats.elapsed),
            truncated: stats.truncated,
            executed_at: stamp(self.clock.now()),
        }
    }
}
