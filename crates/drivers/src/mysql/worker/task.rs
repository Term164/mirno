use super::{Ctx, Delivery, Shared};
use crate::limits;
use crate::mysql::{Established, names::Names};
use crate::{
    ChangeRequest, ChangeSet, Compared, DriverError, DriverEvent, ExplainRequest, Plan, QueryStats,
    ReadQuery, Resolved, SessionRole, net::LocalRoute,
};
use mirno_contracts::{CatalogTable, DatabaseObjects, DefinedObject};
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
    Objects {
        id: u64,
        flags: Arc<JobFlags>,
        timeout: Duration,
        reply: oneshot::Sender<Result<DatabaseObjects, DriverError>>,
    },
    Definition {
        id: u64,
        flags: Arc<JobFlags>,
        object: DefinedObject,
        timeout: Duration,
        reply: oneshot::Sender<Result<Option<String>, DriverError>>,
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

    /// Every job is run the same way, in the same order: it gets the connection, does its work,
    /// ends its transaction and gives the connection back, and only then is the caller answered.
    async fn serve<T>(
        &mut self,
        call: Call,
        reply: oneshot::Sender<Result<T, DriverError>>,
        work: impl AsyncFnOnce(&Self, &mut Conn, &Ctx) -> Result<T, DriverError>,
    ) {
        let Call {
            id,
            flags,
            timeout,
            sink,
        } = call;
        let result = match self.start(id, &flags, timeout, sink).await {
            Err(error) => {
                // It can own the channel of the rows, which closes before the answer.
                drop(work);
                Err(error)
            }
            Ok((mut conn, ctx)) => {
                let outcome = work(self, &mut conn, &ctx).await;
                self.finish(conn, &ctx, outcome).await
            }
        };
        let _ = reply.send(result);
    }

    pub(super) async fn handle(&mut self, job: Job) {
        match job {
            Job::Verify { id, flags, reply } => {
                let call = Call::new(id, flags, Duration::from_millis(limits::CHECK_TIMEOUT_MS));
                self.serve(call, reply, async |worker, conn, ctx| {
                    worker.preflight(conn, ctx).await.map(|_| ())
                })
                .await;
            }
            Job::Query {
                id,
                flags,
                query,
                sink,
                reply,
            } => {
                let call = Call {
                    sink: Some(sink.clone()),
                    ..Call::new(id, flags, query.timeout)
                };
                // The work owns the channel and lets go of it when it is done, so a reader sees
                // it close before the answer.
                self.serve(call, reply, async move |worker, conn, ctx| {
                    let delivery = Delivery {
                        query: &query,
                        sink: &sink,
                    };
                    worker.query(conn, ctx, delivery).await
                })
                .await;
            }
            Job::Catalog {
                id,
                flags,
                timeout,
                reply,
            } => {
                let call = Call::new(id, flags, timeout);
                self.serve(call, reply, async |worker, conn, ctx| {
                    worker.catalog(conn, ctx, timeout).await
                })
                .await;
            }
            Job::Objects {
                id,
                flags,
                timeout,
                reply,
            } => {
                let call = Call::new(id, flags, timeout);
                self.serve(call, reply, async |worker, conn, ctx| {
                    worker.objects(conn, ctx, timeout).await
                })
                .await;
            }
            Job::Definition {
                id,
                flags,
                object,
                timeout,
                reply,
            } => {
                let call = Call::new(id, flags, timeout);
                self.serve(call, reply, async |worker, conn, ctx| {
                    worker.definition(conn, ctx, &object, timeout).await
                })
                .await;
            }
            Job::Explain {
                id,
                flags,
                request,
                reply,
            } => {
                let call = Call::new(id, flags, request.timeout);
                self.serve(call, reply, async |worker, conn, ctx| {
                    worker.explain(conn, ctx, &request).await
                })
                .await;
            }
            Job::ResolveChange {
                id,
                flags,
                request,
                reply,
            } => {
                let call = Call::new(id, flags, request.timeout);
                self.serve(call, reply, async |worker, conn, ctx| {
                    worker.resolve_change(conn, ctx, &request).await
                })
                .await;
            }
            Job::CompareChange {
                id,
                flags,
                set,
                value_max_bytes,
                timeout,
                reply,
            } => {
                let call = Call::new(id, flags, timeout);
                self.serve(call, reply, async |worker, conn, ctx| {
                    worker
                        .compare_change(conn, ctx, &set, value_max_bytes, timeout)
                        .await
                })
                .await;
            }
        }
    }
}

/// What a job says about its own life.
struct Call {
    id: u64,
    flags: Arc<JobFlags>,
    timeout: Duration,
    /// Where its rows go, when it has any.
    sink: Option<mpsc::Sender<DriverEvent>>,
}

impl Call {
    fn new(id: u64, flags: Arc<JobFlags>, timeout: Duration) -> Self {
        Self {
            id,
            flags,
            timeout,
            sink: None,
        }
    }
}
