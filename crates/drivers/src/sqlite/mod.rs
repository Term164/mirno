//! SQLite driver. One thread owns the connection; the async session only sends it jobs.
//!
//! Every session is read-only: `SQLITE_OPEN_READ_ONLY`, `mode=ro`, `query_only`, an authorizer
//! and tightened engine limits. Only `change` opens a file for writing, for one change that a
//! person approved. `sample` writes a new file of its own and never touches another.

mod bind;
mod catalog;
mod change;
mod control;
mod ddl;
mod errors;
mod functions;
mod guard;
mod identity;
mod plan;
mod sample;
mod scope;
mod stream;
mod uri;
mod value;
mod worker;

use crate::stop::{Peer, Stop, closed};
use crate::{
    CancelHandle, ChangeRequest, ChangeSet, ChangeWriter, Compared, DriverError, DriverEvent,
    ExplainRequest, Plan, QueryStats, ReadQuery, Resolved, ServerIdentity, Session, WriteLimits,
    session_capabilities,
};
use async_trait::async_trait;
use chrono::NaiveDate;
use control::{Control, StuckGauge};
use mirno_contracts::{
    Capabilities, Capability, CatalogTable, DatabaseObjects, DefinedObject, ErrorCode,
};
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
    connect_counting(path, StuckGauge::process()).await
}

/// Opens the connection that writes one approved change.
pub(crate) async fn open_writer(
    path: &Path,
    expected: &ServerIdentity,
    set: ChangeSet,
    limits: WriteLimits,
) -> Result<Box<dyn ChangeWriter>, DriverError> {
    change::open_writer(path, expected, set, limits).await
}

/// See [`crate::finish_interrupted_write`].
pub(crate) async fn finish_interrupted_write(path: &Path) -> Result<(), DriverError> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || change::finish_interrupted_write(&path))
        .await
        .map_err(|_| closed())?
}

/// See [`crate::write_sample`].
pub(crate) async fn write_sample(path: &Path, today: NaiveDate) -> Result<(), DriverError> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || sample::write(&path, today))
        .await
        .map_err(|_| closed())?
}

async fn connect_counting(
    path: &Path,
    stuck: Arc<StuckGauge>,
) -> Result<Box<dyn Session>, DriverError> {
    refuse_when_saturated(&stuck)?;
    let started = worker::start(path.to_path_buf(), stuck).await?;
    Ok(Box::new(SqliteSession {
        identity: started.identity,
        writable: started.writable,
        jobs: started.jobs,
        control: started.control,
        grace: Duration::from_millis(guard::engine::STOP_GRACE_MS),
        given_up: AtomicBool::new(false),
    }))
}

/// Too many worker threads are still inside one long engine call after being given up.
fn refuse_when_saturated(stuck: &StuckGauge) -> Result<(), DriverError> {
    if stuck.is_full() {
        return Err(DriverError::new(
            ErrorCode::Busy,
            "Earlier queries are still stopping inside the database engine. Try again in a moment.",
        ));
    }
    Ok(())
}

struct SqliteSession {
    identity: ServerIdentity,
    writable: bool,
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
        refuse_when_saturated(self.control.stuck())?;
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
                    if self.control.stopped() == Some(Stop::Cancel) && !cancelled {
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
        let stop = if cancelled {
            Stop::Cancel
        } else {
            Stop::Timeout
        };
        stop.not_obeyed(Peer::Engine)
    }
}

#[async_trait]
impl Session for SqliteSession {
    fn identity(&self) -> &ServerIdentity {
        &self.identity
    }

    fn capabilities(&self) -> Capabilities {
        let changes = if self.writable {
            Capability::Available
        } else {
            Capability::disabled("The database file is read-only.")
        };
        session_capabilities(Capability::Available, changes)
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

    /// A SQLite file holds tables, views, indexes and triggers, and nothing else.
    async fn objects(&mut self, _timeout: Duration) -> Result<DatabaseObjects, DriverError> {
        Ok(DatabaseObjects::default())
    }

    async fn definition(
        &mut self,
        object: DefinedObject,
        timeout: Duration,
    ) -> Result<Option<String>, DriverError> {
        self.submit(Some(timeout), |id, reply| Job::Definition {
            id,
            object,
            timeout,
            reply,
        })
        .await
    }

    async fn explain(&mut self, request: ExplainRequest) -> Result<Plan, DriverError> {
        self.submit(Some(request.timeout), |id, reply| Job::Explain {
            id,
            request,
            reply,
        })
        .await
    }

    async fn resolve_change(&mut self, request: ChangeRequest) -> Result<Resolved, DriverError> {
        self.submit(Some(request.timeout), |id, reply| Job::Resolve {
            id,
            request,
            reply,
        })
        .await
    }

    async fn compare_change(
        &mut self,
        set: ChangeSet,
        value_max_bytes: usize,
        timeout: Duration,
    ) -> Result<Compared, DriverError> {
        self.submit(Some(timeout), |id, reply| Job::Compare {
            id,
            set,
            value_max_bytes,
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

    /// A gauge of its own, so tests that give threads up do not count each other's.
    fn gauge() -> Arc<StuckGauge> {
        StuckGauge::new(guard::engine::MAX_STUCK_THREADS)
    }

    async fn session(
        dir: &tempfile::TempDir,
        name: &str,
        stuck: &Arc<StuckGauge>,
    ) -> SqliteSession {
        let path = dir.path().join(name);
        rusqlite::Connection::open(&path)
            .expect("create")
            .execute_batch("CREATE TABLE t (x)")
            .expect("schema");
        let started = worker::start(path, Arc::clone(stuck)).await.expect("start");
        SqliteSession {
            identity: started.identity,
            writable: started.writable,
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

    async fn wait_for_stuck(stuck: &StuckGauge, target: usize) {
        let until = Instant::now() + Duration::from_secs(5);
        while stuck.count() != target {
            assert!(
                Instant::now() < until,
                "stuck threads stayed at {}",
                stuck.count()
            );
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    }

    const HOLD: Duration = Duration::from_millis(600);

    #[tokio::test]
    async fn a_deadline_answers_the_caller_and_counts_the_worker_until_it_returns() {
        let dir = tempfile::tempdir().expect("dir");
        let stuck = gauge();
        // The caller is answered shortly after timeout plus grace, not after `HOLD`.
        let first = session(&dir, "a.sqlite", &stuck).await;
        let started = Instant::now();
        let error = stall(&first, Duration::from_millis(100), HOLD)
            .await
            .expect_err("given up");
        assert!(
            started.elapsed() < Duration::from_millis(600),
            "{:?}",
            started.elapsed()
        );
        assert_eq!(error.code, ErrorCode::TimedOut);
        assert!(error.session_lost);
        assert_eq!(stuck.count(), 1);
        // The session is finished; nothing more is queued behind the stuck thread.
        let again = stall(&first, Duration::from_secs(1), Duration::ZERO)
            .await
            .expect_err("closed");
        assert_eq!(again.code, ErrorCode::Disconnected);
        // The thread ends when the call returns, and stops being counted.
        wait_for_stuck(&stuck, 0).await;
    }

    #[tokio::test]
    async fn a_cancel_answers_the_caller_one_grace_later() {
        let dir = tempfile::tempdir().expect("dir");
        let stuck = gauge();
        let second = session(&dir, "b.sqlite", &stuck).await;
        let handle = second.cancel_handle();
        let (result, at) = tokio::join!(stall(&second, Duration::from_secs(60), HOLD), async {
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
        wait_for_stuck(&stuck, 0).await;
    }

    #[tokio::test]
    async fn a_job_that_finishes_in_time_is_not_touched_and_a_stale_cancel_does_not_shorten_the_next()
     {
        let dir = tempfile::tempdir().expect("dir");
        let stuck = gauge();
        let third = session(&dir, "c.sqlite", &stuck).await;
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
        assert_eq!(stuck.count(), 0);
    }

    #[tokio::test]
    async fn a_worker_that_panics_after_being_given_up_stops_being_counted() {
        let dir = tempfile::tempdir().expect("dir");
        let stuck = gauge();
        let fourth = session(&dir, "d.sqlite", &stuck).await;
        fourth
            .submit(Some(Duration::from_millis(10)), |id, reply| Job::Stall {
                id,
                duration: HOLD,
                panics: true,
                reply,
            })
            .await
            .expect_err("given up");
        assert_eq!(stuck.count(), 1);
        wait_for_stuck(&stuck, 0).await;
    }

    /// Past the bound, new work and new connections are refused with a readable reason.
    #[tokio::test]
    async fn past_the_bound_work_and_connections_are_refused_until_threads_return() {
        let dir = tempfile::tempdir().expect("dir");
        let stuck = gauge();
        let mut held = Vec::new();
        for index in 0..guard::engine::MAX_STUCK_THREADS {
            let given_up = session(&dir, &format!("s{index}.sqlite"), &stuck).await;
            let _ = stall(&given_up, Duration::from_millis(10), HOLD)
                .await
                .expect_err("given up");
            held.push(given_up);
        }
        assert_eq!(stuck.count(), guard::engine::MAX_STUCK_THREADS);
        let live = session(&dir, "live.sqlite", &stuck).await;
        let refused = stall(&live, Duration::from_secs(1), Duration::ZERO)
            .await
            .expect_err("busy");
        assert_eq!(refused.code, ErrorCode::Busy);
        assert!(!refused.session_lost);
        let connect_refused = connect_counting(&dir.path().join("live.sqlite"), Arc::clone(&stuck))
            .await
            .err()
            .expect("busy");
        assert_eq!(connect_refused.code, ErrorCode::Busy);
        wait_for_stuck(&stuck, 0).await;
        stall(&live, Duration::from_secs(1), Duration::ZERO)
            .await
            .expect("works again");
        drop(held);
    }
}
