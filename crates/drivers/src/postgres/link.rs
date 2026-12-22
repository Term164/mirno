//! One connection, and the supervision around everything that waits on it.
//!
//! Every wait on the server goes through [`Sup::run`], which watches the statement's deadline, a
//! cancel from outside, and the receiver of the result. When the server does not answer within a
//! short grace after any of them, the caller is answered anyway and the session is given up.

use super::{
    error::{Cause, Failed, Stop},
    limits,
    transport::{Dial, Task},
};
use crate::{DriverError, DriverEvent};
use mirno_contracts::ErrorCode;
use std::{
    future::Future,
    pin::pin,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU8, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{Notify, mpsc},
    task::JoinHandle,
    time::Instant,
};
use tokio_postgres::{CancelToken, Client};

const NO_STOP: u8 = 0;
const CANCELLED: u8 = 1;
const RECEIVER_GONE: u8 = 2;

/// A connection to the server and the task that reads from it.
pub(super) struct Link {
    pub(super) client: Client,
    task: Task,
}

impl Link {
    pub(super) fn new(client: Client, task: Task) -> Self {
        Self { client, task }
    }

    pub(super) fn oversize(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.task.oversize)
    }
}

impl Drop for Link {
    fn drop(&mut self) {
        self.task.handle.abort();
    }
}

/// What the session, its cancel handle and its supervision share.
pub(super) struct Shared {
    running: AtomicBool,
    stop: AtomicU8,
    /// A statement was abandoned. The connection must be rolled back and reset before reuse.
    dirty: AtomicBool,
    cancelled: Notify,
    token: CancelToken,
    dial: Arc<Dial>,
    pending: Mutex<Option<JoinHandle<bool>>>,
    oversize: Arc<AtomicBool>,
}

impl Shared {
    pub(super) fn new(token: CancelToken, dial: Arc<Dial>, oversize: Arc<AtomicBool>) -> Arc<Self> {
        Arc::new(Self {
            running: AtomicBool::new(false),
            stop: AtomicU8::new(NO_STOP),
            dirty: AtomicBool::new(false),
            cancelled: Notify::new(),
            token,
            dial,
            pending: Mutex::new(None),
            oversize,
        })
    }

    pub(super) fn begin(&self) {
        self.stop.store(NO_STOP, Ordering::SeqCst);
        self.running.store(true, Ordering::SeqCst);
    }

    pub(super) fn end(&self) {
        self.running.store(false, Ordering::SeqCst);
    }

    /// Asks the server to stop what the connection runs, if it runs anything.
    pub(super) fn stop_work(self: &Arc<Self>) {
        if self.running.load(Ordering::SeqCst) {
            self.cancel_in_background();
        }
    }

    pub(super) fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::SeqCst)
    }

    pub(super) fn clear_dirty(&self) {
        self.dirty.store(false, Ordering::SeqCst);
    }

    fn stop(&self) -> Option<Stop> {
        match self.stop.load(Ordering::SeqCst) {
            CANCELLED => Some(Stop::Cancel),
            RECEIVER_GONE => Some(Stop::ReceiverGone),
            _ => None,
        }
    }

    /// Records why the statement is being stopped. The first reason stays.
    fn set_stop(&self, stop: Stop) {
        let value = match stop {
            Stop::Cancel => CANCELLED,
            Stop::ReceiverGone => RECEIVER_GONE,
        };
        let _ = self
            .stop
            .compare_exchange(NO_STOP, value, Ordering::SeqCst, Ordering::SeqCst);
    }

    /// Asks the server to stop whatever the connection is running, without waiting for the answer.
    fn cancel_in_background(self: &Arc<Self>) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let shared = Arc::clone(self);
        let handle = runtime.spawn(async move { shared.dial.cancel(&shared.token).await });
        if let Ok(mut slot) = self.pending.lock() {
            *slot = Some(handle);
        }
    }

    /// Waits for a cancel started by [`Shared::cancel_in_background`], so a late cancel cannot land
    /// on the next statement.
    pub(super) async fn settle(&self) {
        let handle = self.pending.lock().ok().and_then(|mut slot| slot.take());
        if let Some(handle) = handle {
            let _ = tokio::time::timeout(
                Duration::from_millis(limits::CANCEL_TIMEOUT_MS + limits::STOP_GRACE_MS),
                handle,
            )
            .await;
        }
    }

    /// For the session's cancel handle.
    pub(super) async fn cancel(&self) -> bool {
        if !self.running.load(Ordering::SeqCst) {
            return false;
        }
        self.set_stop(Stop::Cancel);
        self.cancelled.notify_one();
        self.dial.cancel(&self.token).await
    }
}

/// Makes sure the server stops working for a caller that stopped waiting.
pub(super) struct Abandon {
    shared: Arc<Shared>,
    armed: bool,
}

impl Abandon {
    pub(super) fn new(shared: &Arc<Shared>) -> Self {
        Self {
            shared: Arc::clone(shared),
            armed: true,
        }
    }

    pub(super) fn disarm(mut self) {
        self.armed = false;
    }
}

impl Drop for Abandon {
    fn drop(&mut self) {
        if self.armed {
            self.shared.dirty.store(true, Ordering::SeqCst);
            if self.shared.running.load(Ordering::SeqCst) {
                self.shared.cancel_in_background();
            }
        }
    }
}

fn stopped(stop: Stop) -> DriverError {
    match stop {
        Stop::Cancel => DriverError::new(ErrorCode::Cancelled, "The query was cancelled."),
        Stop::ReceiverGone => {
            DriverError::new(ErrorCode::Cancelled, "The result is no longer wanted.")
        }
    }
}

fn timed_out() -> DriverError {
    DriverError::new(
        ErrorCode::TimedOut,
        "The query took longer than the time allowed and was stopped.",
    )
}

/// Slack for clock differences when deciding that a cancel was the deadline.
const OVERDUE_SLACK: Duration = Duration::from_millis(50);

/// Supervises every wait on the server for one operation.
pub(super) struct Sup<'a> {
    pub(super) shared: &'a Arc<Shared>,
    pub(super) deadline: Instant,
    pub(super) sink: Option<&'a mpsc::Sender<DriverEvent>>,
    /// Errors are cut down to what cannot carry a value.
    pub(super) checked: bool,
}

impl Sup<'_> {
    fn grace() -> Duration {
        Duration::from_millis(limits::STOP_GRACE_MS)
    }

    pub(super) fn cause(&self) -> Cause {
        Cause {
            stop: self.shared.stop(),
            overdue: Instant::now() + OVERDUE_SLACK >= self.deadline,
            checked: self.checked,
            oversize: self.shared.oversize.load(Ordering::SeqCst),
        }
    }

    /// The error for a session whose server did not answer in time.
    fn gave_up(&self) -> DriverError {
        self.shared.dirty.store(true, Ordering::SeqCst);
        self.shared.cancel_in_background();
        match self.shared.stop() {
            Some(stop) => DriverError::new(
                ErrorCode::Cancelled,
                match stop {
                    Stop::Cancel => {
                        "The query was cancelled, but the server did not stop in time, so the connection was closed."
                    }
                    Stop::ReceiverGone => {
                        "The result is no longer wanted, and the server did not stop in time, so the connection was closed."
                    }
                },
            ),
            None => DriverError::new(
                ErrorCode::TimedOut,
                "The query took longer than the time allowed and the server did not stop in time, so the connection was closed.",
            ),
        }
        .session_lost()
    }

    /// Waits for the server. Returns early, with the session given up, when the server does not
    /// react to a deadline, a cancel or a dropped receiver within the grace.
    pub(super) async fn run<T, E: Into<Failed>>(
        &self,
        work: impl Future<Output = Result<T, E>>,
    ) -> Result<T, DriverError> {
        if let Some(stop) = self.shared.stop() {
            return Err(stopped(stop));
        }
        let mut work = pin!(work);
        let mut hard = self.deadline + Self::grace();
        let mut closed_seen = self.sink.is_none();
        let mut cancel_seen = false;
        loop {
            let closed = async {
                match self.sink {
                    Some(sink) => sink.closed().await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                done = &mut work => {
                    return done.map_err(|error| error.into().resolve(self.cause()));
                }
                () = tokio::time::sleep_until(hard) => return Err(self.gave_up()),
                () = closed, if !closed_seen => {
                    closed_seen = true;
                    self.shared.set_stop(Stop::ReceiverGone);
                    self.shared.cancel_in_background();
                    hard = hard.min(Instant::now() + Self::grace());
                }
                () = self.shared.cancelled.notified(), if !cancel_seen => {
                    cancel_seen = true;
                    hard = hard.min(Instant::now() + Self::grace());
                }
            }
        }
    }

    /// Hands an event to the consumer, waiting no longer than the deadline.
    pub(super) async fn deliver(&self, event: DriverEvent) -> Result<(), DriverError> {
        let Some(sink) = self.sink else {
            return Ok(());
        };
        if let Some(stop) = self.shared.stop() {
            return Err(stopped(stop));
        }
        let send = sink.send(event);
        let mut send = pin!(send);
        loop {
            tokio::select! {
                sent = &mut send => {
                    return sent.map_err(|_| {
                        self.shared.set_stop(Stop::ReceiverGone);
                        stopped(Stop::ReceiverGone)
                    });
                }
                () = tokio::time::sleep_until(self.deadline) => return Err(timed_out()),
                () = self.shared.cancelled.notified() => {
                    if let Some(stop) = self.shared.stop() {
                        return Err(stopped(stop));
                    }
                }
            }
        }
    }
}
