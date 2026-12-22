//! The one query pipeline used by people, agents and MCP clients.

use crate::{
    Service,
    access::Authorization,
    results::{PageLookup, ResultMeta},
    runtime::ConnRuntime,
    runtime::Lease,
    service::WorkGuard,
    util::{Guard, internal, stamp},
};
use mirno_contracts::{
    Actor, ArtifactId, CatalogTable, Cell, ConnectionId, ErrorCode, GrantId, NextAction,
    QueryEvent, QueryId, QueryParam, ResultId, ResultPage, ResultSummary, ServiceError,
    ServiceEvent, TableRef, Target, ThreadId, defaults::QueryBudget,
};
use mirno_drivers::{
    DeniedColumn, DriverError, DriverEvent, QueryStats, ReadQuery, ReadScope, SessionRole,
};
use std::{
    collections::{BTreeMap, HashSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU32, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{Notify, mpsc, oneshot, watch};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CancelReason {
    User,
    Shutdown,
    Revoked,
    /// The connection was replaced or removed while the query ran.
    Reconfigured,
    /// The person disconnected while the query ran.
    Disconnected,
    NoListener,
    Stalled,
    Deadline,
}

/// Counts batches sent and acknowledged for one query.
pub(crate) struct AckTracker {
    sent: AtomicU32,
    acked: Mutex<HashSet<u32>>,
    notify: Notify,
}

impl AckTracker {
    pub(crate) fn new() -> Self {
        Self {
            sent: AtomicU32::new(0),
            acked: Mutex::new(HashSet::new()),
            notify: Notify::new(),
        }
    }

    fn unacknowledged(&self) -> usize {
        let acked = self.acked.guard().len();
        (self.sent.load(Ordering::SeqCst) as usize).saturating_sub(acked)
    }

    fn mark_sent(&self) {
        self.sent.fetch_add(1, Ordering::SeqCst);
    }

    pub(crate) fn acknowledge(&self, sequence: u32) -> Result<(), ServiceError> {
        if sequence >= self.sent.load(Ordering::SeqCst) {
            return Err(crate::util::invalid("That batch has not been sent."));
        }
        self.acked.guard().insert(sequence);
        self.notify.notify_one();
        Ok(())
    }
}

pub(crate) struct ActiveQuery {
    pub connection: ConnectionId,
    pub revision: u32,
    pub cancel: watch::Sender<Option<CancelReason>>,
    pub thread: Option<ThreadId>,
    pub grants: Vec<GrantId>,
    pub acks: Arc<AckTracker>,
}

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
    pub result_id: ResultId,
    pub done: oneshot::Receiver<QueryDone>,
}

/// A statement that passed every check before execution.
pub(crate) struct Prepared {
    pub rt: Arc<ConnRuntime>,
    pub auth: Authorization,
    pub tables: Vec<TableRef>,
    /// Every name the SQL check read in the statement. The engine compares them with its own
    /// functions for an agent, since a name could mean a function other than the built-in one.
    pub names: Vec<String>,
    pub target: Target,
    /// What the engine itself must enforce. Open for people.
    pub scope: ReadScope,
}

pub(crate) struct Launch {
    pub actor: Actor,
    pub request_id: String,
    pub prepared: Prepared,
    pub sql: String,
    pub params: Vec<QueryParam>,
    pub artifact: Option<(ArtifactId, u32)>,
    pub thread: Option<ThreadId>,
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

pub(crate) async fn wait_cancel(rx: &mut watch::Receiver<Option<CancelReason>>) -> CancelReason {
    loop {
        if let Some(reason) = *rx.borrow_and_update() {
            return reason;
        }
        if rx.changed().await.is_err() {
            std::future::pending::<()>().await;
        }
    }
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

/// Every column the engine must not read: the connection's `restricted` (table, column) pairs and
/// what the grants deny, as `column` or `table.column`.
///
/// Each one is passed on, also when the definitions do not show it. An engine may leave out what
/// the account cannot read, and a view can still show it. Names match without regard to case, as
/// they do in the checks before this one: a match too many only refuses more.
fn denied_columns(
    default_schema: &str,
    known: &[CatalogTable],
    restricted: &[(String, String)],
    denied_by_grants: &[String],
) -> Vec<DeniedColumn> {
    let mut denied: Vec<DeniedColumn> = Vec::new();
    let mut deny = |table: Option<TableRef>, column: &str| {
        let entry = DeniedColumn {
            table,
            column: column.to_owned(),
        };
        if !denied.contains(&entry) {
            denied.push(entry);
        }
    };
    // A grant hides a column name in every table. The name is taken as it is, dots included.
    for column in denied_by_grants {
        deny(None, column);
    }
    for (table, column) in restricted {
        // A table named without a schema is meant in every schema that shows it, and in the
        // connection's own schema even when it is not shown there.
        deny(
            Some(TableRef {
                schema: default_schema.to_owned(),
                name: table.to_owned(),
            }),
            column,
        );
        let wanted = table.to_lowercase();
        for found in known.iter().filter(|t| t.name.to_lowercase() == wanted) {
            deny(
                Some(TableRef {
                    schema: found.schema.clone(),
                    name: found.name.clone(),
                }),
                column,
            );
        }
    }
    denied
}

impl Service {
    /// Everything that must hold before a read may start. Refusals are audited.
    #[expect(clippy::too_many_arguments, reason = "one pipeline entry point")]
    pub(crate) async fn prepare_read(
        self: &Arc<Self>,
        actor: &Actor,
        rt: Arc<ConnRuntime>,
        pinned_revision: Option<u32>,
        sql: &str,
        params: &[QueryParam],
        request_id: &str,
        purpose: &str,
    ) -> Result<Prepared, ServiceError> {
        let result = self
            .prepare_inner(actor, &rt, pinned_revision, sql, params, purpose)
            .await;
        match result {
            Ok((auth, tables, names)) => Ok(Prepared {
                target: rt.target(),
                scope: if matches!(actor, Actor::Person) {
                    ReadScope::default()
                } else {
                    self.read_scope(&rt, &auth)
                },
                rt,
                auth,
                tables,
                names,
            }),
            Err(error) => {
                let event = self.audit_event(
                    "refused",
                    actor,
                    Some(&rt),
                    request_id,
                    "none",
                    0,
                    None,
                    &format!("refused:{:?}", error.code),
                );
                self.audit(event).await;
                Err(error)
            }
        }
    }

    async fn prepare_inner(
        self: &Arc<Self>,
        actor: &Actor,
        rt: &Arc<ConnRuntime>,
        pinned_revision: Option<u32>,
        sql: &str,
        params: &[QueryParam],
        purpose: &str,
    ) -> Result<(Authorization, Vec<TableRef>, Vec<String>), ServiceError> {
        self.ensure_open()?;
        if rt.is_retired() {
            return Err(rt.retired_error());
        }
        if let Some(revision) = pinned_revision
            && revision != rt.revision()
        {
            return Err(ServiceError::new(
                    ErrorCode::TargetChanged,
                    format!(
                        "{} was reconfigured after this tab was opened. Copy the query to the current version of the connection to run it.",
                        rt.name()
                    ),
                )
                .with_action(NextAction::CopyToCurrentRevision));
        }
        let statement = mirno_policy::classify_read(rt.seed.dialect, sql)?;
        if params.len() > statement.parameters as usize {
            return Err(crate::util::invalid(
                "More values were supplied than the statement has placeholders.",
            ));
        }
        if params.len() < statement.parameters as usize || params.iter().any(|p| p.value.is_none())
        {
            return Err(ServiceError::new(
                ErrorCode::MissingBinding,
                "Fill in a value for every placeholder before running.",
            )
            .with_action(NextAction::FillBindings));
        }
        if matches!(actor, Actor::Person) {
            return Ok((
                Authorization::person(),
                statement.tables.clone(),
                statement.identifiers,
            ));
        }
        let (auth, tables) = self
            .authorize_statement(
                actor,
                rt,
                &statement,
                &[
                    mirno_contracts::GrantAction::ReadMetadata,
                    mirno_contracts::GrantAction::RunQuery,
                ],
                purpose,
            )
            .await?;
        Ok((auth, tables, statement.identifiers))
    }

    /// The scope the engine enforces for an agent or external client: the grant's tables, plus the
    /// connection's restricted columns and the grants' denied columns.
    fn read_scope(&self, rt: &ConnRuntime, auth: &Authorization) -> ReadScope {
        let catalog = rt.cached_catalog();
        let known = catalog
            .as_ref()
            .map(|c| c.tables.as_slice())
            .unwrap_or_default();
        ReadScope {
            tables: auth.tables.clone(),
            denied_columns: denied_columns(
                &rt.default_schema(),
                known,
                &rt.seed.restricted_columns,
                &auth.denied_columns,
            ),
        }
    }

    pub(crate) fn cancel_queries_under(&self, grant: &GrantId) {
        for query in self.queries.guard().values() {
            if query.grants.contains(grant) {
                let _ = query.cancel.send(Some(CancelReason::Revoked));
            }
        }
    }

    /// Stops every query that was accepted for this revision of the connection.
    pub(crate) fn cancel_queries_on(
        &self,
        connection: &ConnectionId,
        revision: u32,
        reason: CancelReason,
    ) {
        for query in self.queries.guard().values() {
            if query.connection == *connection && query.revision == revision {
                let _ = query.cancel.send(Some(reason));
            }
        }
    }

    pub(crate) fn cancel_queries_for_thread(&self, thread: &ThreadId) {
        for query in self.queries.guard().values() {
            if query.thread.as_ref() == Some(thread) {
                let _ = query.cancel.send(Some(CancelReason::User));
            }
        }
    }

    pub(crate) fn cancel_query(&self, id: &QueryId) -> bool {
        match self.queries.guard().get(id) {
            Some(query) => query.cancel.send(Some(CancelReason::User)).is_ok(),
            None => false,
        }
    }

    pub(crate) fn acknowledge(&self, id: &QueryId, sequence: u32) -> Result<(), ServiceError> {
        let acks = self.queries.guard().get(id).map(|q| Arc::clone(&q.acks));
        match acks {
            Some(acks) => acks.acknowledge(sequence),
            None => Ok(()),
        }
    }

    /// Starts the query and returns at once. Exactly one terminal event follows.
    pub(crate) fn launch(self: &Arc<Self>, launch: Launch) -> QueryHandle {
        let query_id = QueryId::generate();
        let result_id = ResultId::generate();
        let (cancel_tx, cancel_rx) = watch::channel(None);
        let acks = Arc::new(AckTracker::new());
        let person = matches!(launch.actor, Actor::Person);
        let ctx = Arc::new(QueryCtx {
            query_id: query_id.clone(),
            result_id: result_id.clone(),
            role: if person {
                SessionRole::Console
            } else {
                SessionRole::AgentReader
            },
            budget: if person {
                self.limits.manual
            } else {
                self.limits.agent
            },
            service_consumes: !person,
            acks: Arc::clone(&acks),
            cancel: cancel_rx,
            launch,
        });
        self.queries.guard().insert(
            query_id.clone(),
            ActiveQuery {
                connection: ctx.launch.prepared.rt.id().clone(),
                revision: ctx.launch.prepared.target.revision,
                cancel: cancel_tx,
                thread: ctx.launch.thread.clone(),
                grants: ctx.launch.prepared.auth.grant_ids.clone(),
                acks,
            },
        );
        let (done_tx, done_rx) = oneshot::channel();
        let guard = WorkGuard::new(self);
        let service = Arc::clone(self);
        tokio::spawn(async move {
            let _guard = guard;
            service.supervise(ctx, done_tx).await;
        });
        QueryHandle {
            query_id,
            result_id,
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
        let elapsed = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        let launch = &ctx.launch;
        let mut rows = None;
        let outcome = match &terminal {
            Terminal::Finished(summary) => {
                rows = Some(summary.rows);
                self.results.finish(&ctx.result_id, summary.clone());
                if let Some((artifact, version)) = &launch.artifact {
                    let (a, v, s) = (artifact.clone(), *version, summary.clone());
                    if let Err(error) = self
                        .store
                        .call_patiently(self.record_patience(), move |db| {
                            db.set_version_result(&a, v, &s)
                        })
                        .await
                    {
                        tracing::warn!(error = %error, "result summary could not be stored");
                    }
                }
                if summary.truncated.is_some() {
                    "finished_truncated".to_owned()
                } else {
                    "finished".to_owned()
                }
            }
            Terminal::Cancelled { confirmed } => {
                if *confirmed {
                    "cancelled".to_owned()
                } else {
                    "cancelled_unconfirmed".to_owned()
                }
            }
            Terminal::Failed(error) => format!("failed:{:?}", error.code),
        };
        let audit = self.audit_event(
            "query",
            &launch.actor,
            Some(&launch.prepared.rt),
            &launch.request_id,
            &launch.prepared.auth.label,
            elapsed,
            rows,
            &outcome,
        );
        self.audit(audit).await;
        self.queries.guard().remove(&ctx.query_id);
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
        self.hub.broadcast(ServiceEvent::Query { event }).await;
        if let Some((artifact, _)) = &launch.artifact
            && let Ok(view) = self.load_artifact(artifact).await
        {
            self.hub
                .broadcast(ServiceEvent::Artifact { artifact: view })
                .await;
        }
        let _ = done.send(QueryDone { terminal });
    }

    async fn emit_query(&self, event: QueryEvent) {
        self.hub.broadcast(ServiceEvent::Query { event }).await;
    }

    async fn run_query(self: &Arc<Self>, ctx: &QueryCtx) -> Terminal {
        let launch = &ctx.launch;
        let rt = &launch.prepared.rt;
        let mut cancel = ctx.cancel.clone();

        let permit = tokio::select! {
            permit = Arc::clone(&rt.permits).acquire_owned() => permit,
            reason = wait_cancel(&mut cancel) => return cancelled_terminal(reason, true),
        };
        let Ok(permit) = permit else {
            return Terminal::Failed(internal("permit", &"semaphore closed"));
        };

        // The wait for the permit can be long. Look again before touching the database. A runtime
        // that was replaced keeps its old revision, so being retired is what ends the query.
        if rt.is_retired() || rt.revision() != launch.prepared.target.revision {
            return Terminal::Failed(
                ServiceError::new(
                    ErrorCode::TargetChanged,
                    format!(
                        "{} was reconfigured before the query could start.",
                        rt.name()
                    ),
                )
                .with_action(NextAction::CopyToCurrentRevision),
            );
        }
        if !matches!(launch.actor, Actor::Person)
            && let Err(error) = self
                .grants_still_live(
                    &launch.prepared.auth.grant_ids,
                    launch.prepared.target.revision,
                )
                .await
        {
            return Terminal::Failed(error);
        }

        let lease = tokio::select! {
            lease = self.lease(rt, ctx.role, launch.artifact.as_ref().map(|(a, _)| a)) => lease,
            reason = wait_cancel(&mut cancel) => return cancelled_terminal(reason, true),
        };
        let mut lease = match lease {
            Ok(lease) => lease,
            Err(error) => return Terminal::Failed(error),
        };

        let expected = rt.expected_identity.guard().clone();
        if expected.is_some_and(|e| e != lease.session().identity().fingerprint) {
            return Terminal::Failed(
                ServiceError::new(
                    ErrorCode::IdentityMismatch,
                    format!(
                        "{} is no longer the database Mirno connected to before. Execution is blocked.",
                        rt.name()
                    ),
                )
                .with_action(NextAction::OpenConnectionSettings),
            );
        }

        // The last look before the engine starts. A change from here on cancels the query,
        // because the sweep that follows a replacement reaches every registered query.
        if rt.is_retired() {
            return Terminal::Failed(rt.retired_error());
        }
        let cancel_handle = lease.session().cancel_handle();
        let batch = self.limits.batch;
        let window = batch.unacknowledged_window.max(1);
        let (sink, mut rx) = mpsc::channel(window);
        let query = ReadQuery {
            sql: launch.sql.clone(),
            params: launch.params.clone(),
            timeout: Duration::from_millis(ctx.budget.timeout_ms),
            max_rows: ctx.budget.max_rows,
            max_bytes: ctx.budget.max_bytes,
            batch_rows: batch.max_rows,
            batch_bytes: batch.max_bytes,
            cell_preview_bytes: self.limits.cell_preview_bytes,
            scope: launch.prepared.scope.clone(),
            names: Some(launch.prepared.names.clone()),
        };
        let grace = Duration::from_millis(self.limits.metadata.timeout_ms);
        let deadline = tokio::time::Instant::now() + query.timeout + grace;
        let ack_timeout = Duration::from_millis(batch.acknowledge_timeout_ms);

        let mut columns = Vec::new();
        let mut sequence = 0u32;
        let mut next_row = 0u32;
        let mut driver_result: Option<Result<QueryStats, DriverError>> = None;
        let mut reason: Option<CancelReason> = None;
        let mut confirmed = true;
        let mut grace_until: Option<tokio::time::Instant> = None;
        let mut stall_since: Option<tokio::time::Instant> = None;
        let mut rx_open = true;

        let mut lease_back: Option<Lease> = None;
        // The engine work runs in its own task, which owns the session. The permit stays with us
        // until that task has really ended, even when we stop waiting for it.
        let mut worker = tokio::spawn(async move {
            let mut lease = lease;
            let result = lease.session().query(query, sink).await;
            (result, lease)
        });
        let mut worker_done = false;
        let wall_end = launch.prepared.auth.expires_at.map(|end| {
            let remaining = (end - self.clock.now()).to_std().unwrap_or(Duration::ZERO);
            tokio::time::Instant::now() + remaining
        });
        let expiry = [wall_end, launch.prepared.auth.deadline]
            .into_iter()
            .flatten()
            .min();
        {
            loop {
                if driver_result.is_some() && !rx_open {
                    break;
                }
                let full = reason.is_none()
                    && !ctx.service_consumes
                    && ctx.acks.unacknowledged() >= window;
                if full {
                    stall_since.get_or_insert_with(tokio::time::Instant::now);
                } else {
                    stall_since = None;
                }
                let stall_at = stall_since.map(|t| t + ack_timeout);
                let wake_at = match (reason, grace_until) {
                    (Some(_), Some(until)) => until,
                    _ => deadline,
                };
                tokio::select! {
                    biased;
                    joined = &mut worker, if !worker_done => {
                        worker_done = true;
                        match joined {
                            Ok((result, back)) => {
                                driver_result = Some(result);
                                lease_back = Some(back);
                            }
                            Err(join) => {
                                tracing::error!(panicked = join.is_panic(), "engine task ended abnormally");
                                driver_result = Some(Err(DriverError::new(
                                    ErrorCode::Internal,
                                    "The query stopped unexpectedly. Nothing was changed.",
                                )
                                .session_lost()));
                            }
                        }
                    }
                    () = async {
                        match expiry {
                            Some(at) => tokio::time::sleep_until(at).await,
                            None => std::future::pending().await,
                        }
                    }, if reason.is_none() => {
                        confirmed = cancel_handle.cancel().await;
                        reason = Some(CancelReason::Revoked);
                        grace_until = Some(tokio::time::Instant::now() + grace);
                    }
                    why = wait_cancel(&mut cancel), if reason.is_none() => {
                        confirmed = cancel_handle.cancel().await;
                        reason = Some(why);
                        grace_until = Some(tokio::time::Instant::now() + grace);
                    }
                    event = rx.recv(), if rx_open && !full => match event {
                        None => rx_open = false,
                        Some(_) if reason.is_some() => {}
                        Some(DriverEvent::Columns(cols)) => {
                            columns = cols.clone();
                            self.results.begin(ResultMeta {
                                result_id: ctx.result_id.clone(),
                                owner: launch.actor.clone(),
                                grant_ids: launch.prepared.auth.grant_ids.clone(),
                                target: launch.prepared.target.clone(),
                                tables: launch.prepared.tables.clone(),
                                columns: cols.clone(),
                                artifact: launch.artifact.clone(),
                                pages: BTreeMap::new(),
                                summary: None,
                            });
                            self.emit_query(QueryEvent::Started {
                                query_id: ctx.query_id.clone(),
                                artifact_id: launch.artifact.as_ref().map(|(a, _)| a.clone()),
                                version: launch.artifact.as_ref().map(|(_, v)| *v),
                                target: launch.prepared.target.clone(),
                                columns: cols,
                                result_id: ctx.result_id.clone(),
                            })
                            .await;
                        }
                        Some(DriverEvent::Rows(rows)) => {
                            let count = u32::try_from(rows.len()).unwrap_or(u32::MAX);
                            self.results.put_page(&ctx.result_id, sequence, next_row, rows);
                            ctx.acks.mark_sent();
                            self.emit_query(QueryEvent::Batch {
                                query_id: ctx.query_id.clone(),
                                sequence,
                                page_id: format!("{}:{sequence}", ctx.result_id),
                                rows: count,
                            })
                            .await;
                            if ctx.service_consumes {
                                let _ = ctx.acks.acknowledge(sequence);
                            } else if !self.hub.has_listener() {
                                confirmed = cancel_handle.cancel().await;
                                reason = Some(CancelReason::NoListener);
                                grace_until = Some(tokio::time::Instant::now() + grace);
                            }
                            sequence += 1;
                            next_row = next_row.saturating_add(count);
                        }
                    },
                    () = ctx.acks.notify.notified(), if full => {}
                    () = async {
                        match stall_at {
                            Some(at) => tokio::time::sleep_until(at).await,
                            None => std::future::pending().await,
                        }
                    }, if full => {
                        confirmed = cancel_handle.cancel().await;
                        reason = Some(CancelReason::Stalled);
                        grace_until = Some(tokio::time::Instant::now() + grace);
                    }
                    () = tokio::time::sleep_until(wake_at) => {
                        if reason.is_none() {
                            confirmed = cancel_handle.cancel().await;
                            reason = Some(CancelReason::Deadline);
                            grace_until = Some(tokio::time::Instant::now() + grace);
                        } else {
                            confirmed = false;
                            break;
                        }
                    }
                }
            }
        }

        if !worker_done {
            // The engine did not stop in time. The session is discarded with the worker, and the
            // permit is held until the worker ends so stuck work cannot pile up.
            tokio::spawn(async move {
                let _ = worker.await;
                drop(permit);
            });
        }
        if let Some(why) = reason {
            return cancelled_terminal(why, confirmed && worker_done);
        }
        match driver_result {
            Some(Ok(stats)) => {
                let summary = ResultSummary {
                    result_id: ctx.result_id.clone(),
                    target: launch.prepared.target.clone(),
                    columns,
                    rows: stats.rows,
                    pages: sequence,
                    elapsed_ms: u32::try_from(stats.elapsed.as_millis()).unwrap_or(u32::MAX),
                    truncated: stats.truncated,
                    executed_at: stamp(self.clock.now()),
                };
                if let Some(lease) = lease_back {
                    lease.release();
                }
                Terminal::Finished(summary)
            }
            Some(Err(error)) => Terminal::Failed(error.into()),
            None => Terminal::Failed(ServiceError::new(
                ErrorCode::Internal,
                "The query ended without an answer.",
            )),
        }
    }

    /// Fetches a stored page for `requester`, rechecking who owns it and whether its grant still holds.
    pub(crate) async fn fetch_page(
        self: &Arc<Self>,
        requester: &Actor,
        result_id: &ResultId,
        sequence: u32,
    ) -> Result<ResultPage, ServiceError> {
        let meta = self.authorize_result(requester, result_id).await?;
        match self.results.get_page(&meta.result_id, sequence) {
            PageLookup::Found(page) => Ok(page),
            PageLookup::Expired | PageLookup::Unknown => Err(ServiceError::new(
                ErrorCode::ResultExpired,
                "Those rows are no longer kept in memory. Run the query again to see them.",
            )
            .with_action(NextAction::RunAgain)),
            PageLookup::OutOfRange => Err(crate::util::invalid("That page does not exist.")),
        }
    }

    /// Checks that `requester` may use the handle: it must own it, and an agent's grant must still hold.
    pub(crate) async fn authorize_result(
        self: &Arc<Self>,
        requester: &Actor,
        result_id: &ResultId,
    ) -> Result<ResultMeta, ServiceError> {
        let Some(meta) = self.results.meta(result_id) else {
            return Err(ServiceError::new(
                ErrorCode::ResultExpired,
                "That result is no longer kept in memory. Run the query again to see it.",
            )
            .with_action(NextAction::RunAgain));
        };
        if !matches!(requester, Actor::Person) && requester != &meta.owner {
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "That result handle was not created by this caller.",
            ));
        }
        if matches!(meta.owner, Actor::Person) {
            return Ok(meta);
        }
        let rt = self.runtime(&meta.target.connection_id)?;
        if rt.revision() != meta.target.revision {
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "The connection changed after this result was produced.",
            ));
        }
        self.grants_still_live(&meta.grant_ids, rt.revision())
            .await?;
        Ok(meta)
    }

    pub(crate) fn first_page(&self, result_id: &ResultId) -> Option<ResultPage> {
        match self.results.get_page(result_id, 0) {
            PageLookup::Found(page) => Some(page),
            _ => None,
        }
    }

    pub(crate) fn rows_of(page: &ResultPage, limit: usize) -> Vec<&Vec<Cell>> {
        page.rows.iter().take(limit).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mirno_contracts::RelationKind;

    fn known(schema: &str, name: &str) -> CatalogTable {
        CatalogTable {
            schema: schema.to_owned(),
            name: name.to_owned(),
            kind: RelationKind::Table,
            columns: vec![],
            indexes: vec![],
            foreign_keys: vec![],
            triggers: vec![],
            approximate_rows: None,
            comment: None,
        }
    }

    fn names(denied: &[DeniedColumn]) -> Vec<String> {
        denied
            .iter()
            .map(|d| match &d.table {
                Some(t) => format!("{}.{}.{}", t.schema, t.name, d.column),
                None => format!("*.{}", d.column),
            })
            .collect()
    }

    #[test]
    fn a_restricted_table_is_found_in_every_schema_whatever_its_case() {
        let tables = [
            known("core", "Accounts"),
            known("archive", "ACCOUNTS"),
            known("core", "events"),
        ];
        let restricted = [("accounts".to_owned(), "ssn".to_owned())];
        assert_eq!(
            names(&denied_columns("core", &tables, &restricted, &[])),
            [
                "core.accounts.ssn",
                "core.Accounts.ssn",
                "archive.ACCOUNTS.ssn"
            ]
        );
    }

    #[test]
    fn nothing_is_left_out_when_no_table_is_known() {
        let restricted = [("accounts".to_owned(), "ssn".to_owned())];
        let grants = ["salary".to_owned(), "a.b".to_owned()];
        assert_eq!(
            names(&denied_columns("core", &[], &restricted, &grants)),
            ["*.salary", "*.a.b", "core.accounts.ssn"]
        );
    }
}
