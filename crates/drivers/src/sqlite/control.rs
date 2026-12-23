//! Shared stop flags for the worker thread, usable from any thread while a job runs.

use super::guard::engine;
use crate::stop::{Stop, StopCell};
use rusqlite::InterruptHandle;
use std::{
    sync::{
        Arc, LazyLock, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Instant,
};
use tokio::sync::Notify;

/// Worker threads that were given up on and have not returned yet. A thread inside one long
/// engine call cannot be stopped, so these are counted and new work is refused past a bound.
///
/// Connections in one process share one gauge, so the bound holds for all of them together.
pub(crate) struct StuckGauge {
    count: AtomicUsize,
    limit: usize,
}

impl StuckGauge {
    pub fn new(limit: usize) -> Arc<Self> {
        Arc::new(Self {
            count: AtomicUsize::new(0),
            limit,
        })
    }

    /// The gauge every connection of the process uses.
    pub fn process() -> Arc<Self> {
        static PROCESS: LazyLock<Arc<StuckGauge>> =
            LazyLock::new(|| StuckGauge::new(engine::MAX_STUCK_THREADS));
        Arc::clone(&PROCESS)
    }

    pub fn count(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }

    pub fn is_full(&self) -> bool {
        self.count() >= self.limit
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Life {
    Running,
    Abandoned,
    Finished,
}

pub(crate) struct Control {
    active: Mutex<Option<u64>>,
    stop: StopCell,
    next_id: AtomicU64,
    interrupt: InterruptHandle,
    life: Mutex<Life>,
    /// Wakes the caller waiting on a job when that job is cancelled.
    cancelled: Notify,
    stuck: Arc<StuckGauge>,
}

impl Control {
    pub fn new(interrupt: InterruptHandle, stuck: Arc<StuckGauge>) -> Self {
        Self {
            active: Mutex::new(None),
            stop: StopCell::new(),
            next_id: AtomicU64::new(1),
            interrupt,
            life: Mutex::new(Life::Running),
            cancelled: Notify::new(),
            stuck,
        }
    }

    pub fn stuck(&self) -> &StuckGauge {
        &self.stuck
    }

    /// Completes when a cancel reaches the running job.
    pub async fn cancel_requested(&self) {
        self.cancelled.notified().await;
    }

    /// The caller stops waiting for a worker that has not answered. The thread is told to end as
    /// soon as it returns, and is counted until it does.
    pub fn abandon(&self) {
        if let Ok(mut life) = self.life.lock()
            && *life == Life::Running
        {
            *life = Life::Abandoned;
            self.stuck.count.fetch_add(1, Ordering::SeqCst);
        }
        self.shutdown();
    }

    /// Called by the worker thread as it exits.
    pub fn finished(&self) {
        if let Ok(mut life) = self.life.lock() {
            if *life == Life::Abandoned {
                self.stuck.count.fetch_sub(1, Ordering::SeqCst);
            }
            *life = Life::Finished;
        }
    }

    pub fn next_job(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Called by the worker when it picks a job up.
    pub fn begin(&self, id: u64) {
        if let Ok(mut active) = self.active.lock() {
            if self.stop.get() != Some(Stop::Shutdown) {
                self.stop.clear();
            }
            *active = Some(id);
        }
    }

    pub fn end(&self) {
        if let Ok(mut active) = self.active.lock() {
            *active = None;
        }
    }

    /// Stops the running job, if there is one. Returns true when a job was running.
    pub fn cancel_running(&self) -> bool {
        self.cancel_matching(None)
    }

    /// Stops job `id` only if it is the one running now.
    pub fn cancel_job(&self, id: u64) -> bool {
        self.cancel_matching(Some(id))
    }

    fn cancel_matching(&self, id: Option<u64>) -> bool {
        let Ok(active) = self.active.lock() else {
            return false;
        };
        match *active {
            Some(running) if id.is_none_or(|wanted| wanted == running) => {
                self.stop.record(Stop::Cancel);
                self.interrupt.interrupt();
                self.cancelled.notify_one();
                true
            }
            _ => false,
        }
    }

    /// Ends the session: stops whatever is running and refuses further work.
    pub fn shutdown(&self) {
        self.stop.overwrite(Stop::Shutdown);
        self.interrupt.interrupt();
    }

    /// Records a stop reason unless one is already set.
    pub fn record(&self, stop: Stop) {
        self.stop.record(stop);
    }

    pub fn stopped(&self) -> Option<Stop> {
        self.stop.get()
    }

    /// The current stop reason, treating an expired deadline as a timeout.
    pub fn check(&self, deadline: Instant) -> Option<Stop> {
        if let Some(stop) = self.stopped() {
            return Some(stop);
        }
        if Instant::now() >= deadline {
            self.record(Stop::Timeout);
            return self.stopped();
        }
        None
    }
}
