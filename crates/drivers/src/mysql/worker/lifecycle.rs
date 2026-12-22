use super::{JobFlags, Worker};
use crate::mysql::errors::{Phase, map};
use crate::{DriverError, DriverEvent, SessionRole};
use mirno_contracts::ErrorCode;
use mysql_async::{Conn, prelude::Queryable};
use std::{
    future::Future,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU8, Ordering},
    },
    time::Duration,
};
use tokio::{sync::mpsc, time::Instant};

/// Why a job is ending early.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Stop {
    Cancel = 1,
    Timeout = 2,
    Abandoned = 3,
    ReceiverGone = 4,
}

pub(super) fn stop_error(stop: Stop) -> DriverError {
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

pub(super) fn closed() -> DriverError {
    DriverError::new(
        ErrorCode::Disconnected,
        "The database connection is closed.",
    )
    .session_lost()
}

/// Everything one job needs to know about its own life.
pub(super) struct Ctx {
    pub(super) id: u64,
    pub(super) flags: Arc<JobFlags>,
    pub(super) deadline: Instant,
    pub(super) started: std::time::Instant,
    pub(super) sink: Option<mpsc::Sender<DriverEvent>>,
    pub(super) stop: AtomicU8,
    pub(super) killed_at: Mutex<Option<Instant>>,
}

impl Ctx {
    pub(super) fn recorded(&self) -> Option<Stop> {
        match self.stop.load(Ordering::SeqCst) {
            1 => Some(Stop::Cancel),
            2 => Some(Stop::Timeout),
            3 => Some(Stop::Abandoned),
            4 => Some(Stop::ReceiverGone),
            _ => None,
        }
    }

    pub(super) fn record(&self, stop: Stop) {
        let _ = self
            .stop
            .compare_exchange(0, stop as u8, Ordering::SeqCst, Ordering::SeqCst);
    }

    /// The reason to stop, if there is one. A deadline that has passed counts even when the
    /// statement came back normally, because an interrupted statement can look complete.
    pub(super) fn pending_stop(&self) -> Option<Stop> {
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

    pub(super) fn killed_at(&self) -> Option<Instant> {
        self.killed_at.lock().ok().and_then(|slot| *slot)
    }

    pub(super) fn mark_killed(&self) {
        if let Ok(mut slot) = self.killed_at.lock() {
            slot.get_or_insert_with(Instant::now);
        }
    }

    pub(super) async fn sink_closed(&self) {
        match &self.sink {
            Some(sink) => sink.closed().await,
            None => std::future::pending().await,
        }
    }
}

impl Worker {
    /// Takes the connection and marks the job as running.
    pub(super) async fn start(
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
    pub(super) async fn finish<T>(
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

    pub(super) async fn cleanup(&self, conn: &mut Conn) -> bool {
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
    pub(super) async fn kill(&self, ctx: &Ctx) {
        if ctx.killed_at().is_none() {
            self.shared.kill_running(ctx.id).await;
            ctx.mark_killed();
        }
    }

    /// Polls `future`. When the job has to stop, kills the statement and keeps polling for the
    /// server's answer, so the connection is never left in the middle of a protocol exchange.
    /// `None` means the server did not answer within the grace after the kill.
    pub(super) async fn drive<F: Future>(&self, ctx: &Ctx, future: F) -> Option<F::Output> {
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

    pub(super) fn gave_up(&self, ctx: &Ctx) -> DriverError {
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
    pub(super) fn failure(
        &self,
        ctx: &Ctx,
        error: &mysql_async::Error,
        phase: Phase,
    ) -> DriverError {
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
    pub(super) async fn step<T, F>(
        &self,
        ctx: &Ctx,
        phase: Phase,
        future: F,
    ) -> Result<T, DriverError>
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
}
