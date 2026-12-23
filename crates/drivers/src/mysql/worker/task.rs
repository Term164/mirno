use super::{Delivery, Shared};
use crate::limits;
use crate::mysql::{Established, names::Names};
use crate::{
    ChangeRequest, ChangeSet, Compared, DriverError, DriverEvent, ExplainRequest, Plan, QueryStats,
    ReadQuery, Resolved, SessionRole, net::LocalRoute,
};
use mirno_contracts::CatalogTable;
use mysql_async::Conn;
use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};
use tokio::sync::{Notify, mpsc, oneshot};

/// What the caller can change about a running job.
pub(in crate::mysql) struct JobFlags {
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

pub(in crate::mysql) enum Job {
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
        request: ExplainRequest,
        reply: oneshot::Sender<Result<Plan, DriverError>>,
    },
    ResolveChange {
        id: u64,
        flags: Arc<JobFlags>,
        request: Box<ChangeRequest>,
        reply: oneshot::Sender<Result<Resolved, DriverError>>,
    },
    CompareChange {
        id: u64,
        flags: Arc<JobFlags>,
        set: Box<ChangeSet>,
        value_max_bytes: usize,
        timeout: Duration,
        reply: oneshot::Sender<Result<Compared, DriverError>>,
    },
}

pub(in crate::mysql) struct Worker {
    pub(super) conn: Option<Conn>,
    pub(super) _route: LocalRoute,
    pub(super) shared: Arc<Shared>,
    pub(super) role: SessionRole,
    pub(super) database: String,
    pub(super) expected_uuid: String,
    pub(super) names: Names,
    pub(super) lock_list_ok: bool,
    pub(super) probe: String,
    pub(super) grace: Duration,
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
            expected_uuid: established.server_uuid,
            names: established.names,
            lock_list_ok: established.lock_list_ok,
            probe: established.probe,
            grace: Duration::from_millis(limits::SERVER_STOP_GRACE_MS),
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

    pub(super) async fn handle(&mut self, job: Job) {
        match job {
            Job::Verify { id, flags, reply } => {
                let result = match self
                    .start(
                        id,
                        &flags,
                        Duration::from_millis(limits::CHECK_TIMEOUT_MS),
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
                        let outcome = self
                            .query(
                                &mut conn,
                                &ctx,
                                Delivery {
                                    query: &query,
                                    sink: &sink,
                                },
                            )
                            .await;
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
                request,
                reply,
            } => {
                let result = match self.start(id, &flags, request.timeout, None).await {
                    Err(error) => Err(error),
                    Ok((mut conn, ctx)) => {
                        let outcome = self.explain(&mut conn, &ctx, &request).await;
                        self.finish(conn, &ctx, outcome).await
                    }
                };
                let _ = reply.send(result);
            }
            Job::ResolveChange {
                id,
                flags,
                request,
                reply,
            } => {
                let result = match self.start(id, &flags, request.timeout, None).await {
                    Err(error) => Err(error),
                    Ok((mut conn, ctx)) => {
                        let outcome = self.resolve_change(&mut conn, &ctx, &request).await;
                        self.finish(conn, &ctx, outcome).await
                    }
                };
                let _ = reply.send(result);
            }
            Job::CompareChange {
                id,
                flags,
                set,
                value_max_bytes,
                timeout,
                reply,
            } => {
                let result = match self.start(id, &flags, timeout, None).await {
                    Err(error) => Err(error),
                    Ok((mut conn, ctx)) => {
                        let outcome = self
                            .compare_change(&mut conn, &ctx, &set, value_max_bytes, timeout)
                            .await;
                        self.finish(conn, &ctx, outcome).await
                    }
                };
                let _ = reply.send(result);
            }
        }
    }
}
