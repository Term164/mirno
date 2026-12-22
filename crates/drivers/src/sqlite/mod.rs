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
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::{mpsc, oneshot};
use worker::Job;

/// Opens a read-only session on the SQLite file at `path`. Never creates a file.
pub(crate) async fn connect(path: &Path) -> Result<Box<dyn Session>, DriverError> {
    refuse_when_saturated()?;
    let started = worker::start(path.to_path_buf()).await?;
    Ok(Box::new(SqliteSession {
        identity: started.identity,
        jobs: started.jobs,
        control: started.control,
        grace: Duration::from_millis(guard::engine::STOP_GRACE_MS),
        given_up: AtomicBool::new(false),
    }))
}

/// Too many worker threads are still inside one long engine call after being given up.
fn refuse_when_saturated() -> Result<(), DriverError> {
    if control::stuck_threads() >= guard::engine::MAX_STUCK_THREADS {
        return Err(DriverError::new(
            ErrorCode::Busy,
            "Earlier queries are still stopping inside the database engine. Try again in a moment.",
        ));
    }
    Ok(())
}

struct SqliteSession {
    identity: ServerIdentity,
    jobs: mpsc::UnboundedSender<Job>,
    control: Arc<Control>,
    /// How long to wait for the engine after a deadline or a cancel before giving up on it.
    grace: Duration,
    /// The worker thread did not stop in time and was given up; the session is finished.
    given_up: AtomicBool,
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
    /// Sends a job and waits for its answer. When `timeout` is given, the caller is answered no
    /// later than `grace` after the deadline, and `grace` after a cancel, even if the engine is
    /// still inside one call that cannot be interrupted. The worker is then given up.
    async fn submit<T>(
        &self,
        timeout: Option<Duration>,
        build: impl FnOnce(u64, oneshot::Sender<Result<T, DriverError>>) -> Job,
    ) -> Result<T, DriverError> {
        if self.given_up.load(Ordering::SeqCst) {
            return Err(closed());
        }
        refuse_when_saturated()?;
        let id = self.control.next_job();
        let (reply, answer) = oneshot::channel();
        self.jobs.send(build(id, reply)).map_err(|_| closed())?;
        let mut guard = JobGuard {
            control: &self.control,
            id,
            armed: true,
        };
        let mut answer = std::pin::pin!(answer);
        let mut cancelled = false;
        let mut limit = timeout.map(|t| tokio::time::Instant::now() + t + self.grace);
        let result = loop {
            let expiry = async {
                match limit {
                    Some(at) => tokio::time::sleep_until(at).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                answered = &mut answer => break answered.map_err(|_| closed())?,
                () = expiry => return Err(self.give_up(cancelled)),
                () = self.control.cancel_requested() => {
                    // A wake-up left over from an earlier job carries no stop reason.
                    if self.control.stopped() == Some(control::Stop::Cancel) && !cancelled {
                        cancelled = true;
                        let soon = tokio::time::Instant::now() + self.grace;
                        limit = Some(limit.map_or(soon, |at| at.min(soon)));
                    }
                }
            }
        };
        guard.armed = false;
        result
    }

    fn give_up(&self, cancelled: bool) -> DriverError {
        self.given_up.store(true, Ordering::SeqCst);
        self.control.abandon();
        if cancelled {
            DriverError::new(
                ErrorCode::Cancelled,
                "The query was cancelled, but the database engine did not stop in time, so the connection was closed.",
            )
        } else {
            DriverError::new(
                ErrorCode::TimedOut,
                "The query took longer than the time allowed and the database engine did not stop in time, so the connection was closed.",
            )
        }
        .session_lost()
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
        self.submit(None, |_, reply| Job::Verify { reply }).await
    }

    async fn query(
        &mut self,
        query: ReadQuery,
        sink: mpsc::Sender<DriverEvent>,
    ) -> Result<QueryStats, DriverError> {
        let timeout = query.timeout;
        self.submit(Some(timeout), |id, reply| Job::Query {
            id,
            query,
            sink,
            reply,
        })
        .await
    }

    async fn catalog(&mut self, timeout: Duration) -> Result<Vec<CatalogTable>, DriverError> {
        self.submit(Some(timeout), |id, reply| Job::Catalog {
            id,
            timeout,
            reply,
        })
        .await
    }

    async fn explain(
        &mut self,
        sql: String,
        params: Vec<QueryParam>,
        scope: ReadScope,
        timeout: Duration,
    ) -> Result<(Vec<ExplainNode>, String), DriverError> {
        self.submit(Some(timeout), |id, reply| Job::Explain {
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

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod tests {
    use super::*;
    use std::time::Instant;

    async fn session(dir: &tempfile::TempDir, name: &str) -> SqliteSession {
        let path = dir.path().join(name);
        rusqlite::Connection::open(&path)
            .expect("create")
            .execute_batch("CREATE TABLE t (x)")
            .expect("schema");
        let started = worker::start(path).await.expect("start");
        SqliteSession {
            identity: started.identity,
            jobs: started.jobs,
            control: started.control,
            grace: Duration::from_millis(50),
            given_up: AtomicBool::new(false),
        }
    }

    async fn stall(
        session: &SqliteSession,
        timeout: Duration,
        hold: Duration,
    ) -> Result<(), DriverError> {
        session
            .submit(Some(timeout), |id, reply| Job::Stall {
                id,
                duration: hold,
                panics: false,
                reply,
            })
            .await
    }

    async fn wait_for_stuck(target: usize) {
        let until = Instant::now() + Duration::from_secs(5);
        while control::stuck_threads() != target {
            assert!(
                Instant::now() < until,
                "stuck threads stayed at {}",
                control::stuck_threads()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    /// One test, because the count of given-up threads is shared by the whole process.
    #[tokio::test]
    async fn a_worker_that_will_not_stop_is_given_up_and_counted() {
        let dir = tempfile::tempdir().expect("dir");
        let hold = Duration::from_millis(600);

        // A deadline: the caller is answered shortly after timeout plus grace, not after `hold`.
        let first = session(&dir, "a.sqlite").await;
        let started = Instant::now();
        let error = stall(&first, Duration::from_millis(100), hold)
            .await
            .expect_err("given up");
        assert!(
            started.elapsed() < Duration::from_millis(600),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(error.code, ErrorCode::TimedOut);
        assert!(error.session_lost);
        assert_eq!(control::stuck_threads(), 1);
        // The session is finished; nothing more is queued behind the stuck thread.
        let again = stall(&first, Duration::from_secs(1), Duration::ZERO)
            .await
            .expect_err("closed");
        assert_eq!(again.code, ErrorCode::Disconnected);
        // The thread ends when the call returns, and stops being counted.
        wait_for_stuck(0).await;

        // A cancel: the caller is answered grace after the cancel.
        let second = session(&dir, "b.sqlite").await;
        let handle = second.cancel_handle();
        let (result, at) = tokio::join!(stall(&second, Duration::from_secs(60), hold), async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            assert!(handle.cancel().await);
            Instant::now()
        });
        assert_eq!(result.expect_err("cancelled").code, ErrorCode::Cancelled);
        assert!(
            at.elapsed() < Duration::from_millis(400),
            "{:?}",
            at.elapsed()
        );
        wait_for_stuck(0).await;

        // A job that finishes in time is not touched, and a stale cancel does not shorten the next.
        let third = session(&dir, "c.sqlite").await;
        stall(
            &third,
            Duration::from_millis(500),
            Duration::from_millis(20),
        )
        .await
        .expect("in time");
        assert!(!third.control.cancel_running());
        stall(
            &third,
            Duration::from_millis(500),
            Duration::from_millis(200),
        )
        .await
        .expect("not shortened");
        assert_eq!(control::stuck_threads(), 0);

        // A worker that panics after being given up stops being counted too.
        let fourth = session(&dir, "d.sqlite").await;
        fourth
            .submit(Some(Duration::from_millis(10)), |id, reply| Job::Stall {
                id,
                duration: hold,
                panics: true,
                reply,
            })
            .await
            .expect_err("given up");
        assert_eq!(control::stuck_threads(), 1);
        wait_for_stuck(0).await;

        // The bound: past it, new work and new connections are refused with a readable reason.
        let mut held = Vec::new();
        for index in 0..guard::engine::MAX_STUCK_THREADS {
            let stuck = session(&dir, &format!("s{index}.sqlite")).await;
            let _ = stall(&stuck, Duration::from_millis(10), hold)
                .await
                .expect_err("given up");
            held.push(stuck);
        }
        assert_eq!(control::stuck_threads(), guard::engine::MAX_STUCK_THREADS);
        let live = session(&dir, "live.sqlite").await;
        let refused = stall(&live, Duration::from_secs(1), Duration::ZERO)
            .await
            .expect_err("busy");
        assert_eq!(refused.code, ErrorCode::Busy);
        assert!(!refused.session_lost);
        let connect_refused = connect(&dir.path().join("live.sqlite"))
            .await
            .err()
            .expect("busy");
        assert_eq!(connect_refused.code, ErrorCode::Busy);
        wait_for_stuck(0).await;
        stall(&live, Duration::from_secs(1), Duration::ZERO)
            .await
            .expect("works again");
        drop(held);
    }
}
