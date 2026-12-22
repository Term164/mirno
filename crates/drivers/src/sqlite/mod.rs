//! SQLite driver. One thread owns the connection; the async session only sends it jobs.
//!
//! Every connection is read-only: `SQLITE_OPEN_READ_ONLY`, `mode=ro`, `query_only`, an authorizer
//! and tightened engine limits. Nothing in this module can open a writer.

mod catalog;
mod control;
mod ddl;
mod functions;
mod guard;
mod identity;
mod scope;
mod uri;
mod value;
mod worker;

use crate::{
    CancelHandle, DriverError, DriverEvent, QueryStats, ReadQuery, ReadScope, ServerIdentity,
    Session,
};
use async_trait::async_trait;
use control::Control;
use mirno_contracts::{Capabilities, Capability, CatalogTable, ErrorCode, ExplainNode, QueryParam};
use std::{path::Path, sync::Arc, time::Duration};
use tokio::sync::{mpsc, oneshot};
use worker::Job;

/// Opens a read-only session on the SQLite file at `path`. Never creates a file.
pub(crate) async fn connect(path: &Path) -> Result<Box<dyn Session>, DriverError> {
    let started = worker::start(path.to_path_buf()).await?;
    Ok(Box::new(SqliteSession {
        identity: started.identity,
        jobs: started.jobs,
        control: started.control,
    }))
}

struct SqliteSession {
    identity: ServerIdentity,
    jobs: mpsc::UnboundedSender<Job>,
    control: Arc<Control>,
}

impl Drop for SqliteSession {
    fn drop(&mut self) {
        self.control.shutdown();
    }
}

/// Cancels a job if the caller stops waiting for it.
struct JobGuard<'a> {
    control: &'a Control,
    id: u64,
    armed: bool,
}

impl Drop for JobGuard<'_> {
    fn drop(&mut self) {
        if self.armed {
            self.control.cancel_job(self.id);
        }
    }
}

struct SqliteCancel {
    control: Arc<Control>,
}

#[async_trait]
impl CancelHandle for SqliteCancel {
    async fn cancel(&self) -> bool {
        self.control.cancel_running()
    }
}

fn closed() -> DriverError {
    DriverError::new(
        ErrorCode::Disconnected,
        "The database connection is closed.",
    )
    .session_lost()
}

impl SqliteSession {
    async fn submit<T>(
        &self,
        build: impl FnOnce(u64, oneshot::Sender<Result<T, DriverError>>) -> Job,
    ) -> Result<T, DriverError> {
        let id = self.control.next_job();
        let (reply, answer) = oneshot::channel();
        self.jobs.send(build(id, reply)).map_err(|_| closed())?;
        let mut guard = JobGuard {
            control: &self.control,
            id,
            armed: true,
        };
        let result = answer.await.map_err(|_| closed())?;
        guard.armed = false;
        result
    }
}

#[async_trait]
impl Session for SqliteSession {
    fn identity(&self) -> &ServerIdentity {
        &self.identity
    }

    fn capabilities(&self) -> Capabilities {
        let reviewed_changes = "Reviewed changes are not available in this build.";
        Capabilities {
            introspection: Capability::Available,
            cancellation: Capability::Available,
            safe_reads: Capability::Available,
            explain: Capability::Available,
            transactional_writes: Capability::disabled(reviewed_changes),
            recovery: Capability::disabled(reviewed_changes),
        }
    }

    fn cancel_handle(&self) -> Arc<dyn CancelHandle> {
        Arc::new(SqliteCancel {
            control: Arc::clone(&self.control),
        })
    }

    async fn verify_identity(&mut self) -> Result<(), DriverError> {
        let (reply, answer) = oneshot::channel();
        self.jobs
            .send(Job::Verify { reply })
            .map_err(|_| closed())?;
        answer.await.map_err(|_| closed())?
    }

    async fn query(
        &mut self,
        query: ReadQuery,
        sink: mpsc::Sender<DriverEvent>,
    ) -> Result<QueryStats, DriverError> {
        self.submit(|id, reply| Job::Query {
            id,
            query,
            sink,
            reply,
        })
        .await
    }

    async fn catalog(&mut self, timeout: Duration) -> Result<Vec<CatalogTable>, DriverError> {
        self.submit(|id, reply| Job::Catalog { id, timeout, reply })
            .await
    }

    async fn explain(
        &mut self,
        sql: String,
        params: Vec<QueryParam>,
        scope: ReadScope,
        timeout: Duration,
    ) -> Result<(Vec<ExplainNode>, String), DriverError> {
        self.submit(|id, reply| Job::Explain {
            id,
            sql,
            params,
            scope,
            timeout,
            reply,
        })
        .await
    }
}
