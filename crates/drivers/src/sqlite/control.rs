//! Shared stop flags for the worker thread, usable from any thread while a job runs.

use crate::stop::Stop;
use rusqlite::InterruptHandle;
use std::{
    sync::{
        Mutex,
        atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering},
    },
    time::Instant,
};
use tokio::sync::Notify;

/// Worker threads that were given up on and have not returned yet. A thread inside one long
/// engine call cannot be stopped, so these are counted and new work is refused past a bound.
static STUCK: AtomicUsize = AtomicUsize::new(0);

pub(crate) fn stuck_threads() -> usize {
    STUCK.load(Ordering::SeqCst)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Life {
    Running,
    Abandoned,
    Finished,
}

pub(crate) struct Control {
    active: Mutex<Option<u64>>,
    stop: AtomicU8,
    next_id: AtomicU64,
    interrupt: InterruptHandle,
    life: Mutex<Life>,
    /// Wakes the caller waiting on a job when that job is cancelled.
    cancelled: Notify,
}

impl Control {
    pub fn new(interrupt: InterruptHandle) -> Self {
        Self {
            active: Mutex::new(None),
            stop: AtomicU8::new(0),
            next_id: AtomicU64::new(1),
            interrupt,
            life: Mutex::new(Life::Running),
            cancelled: Notify::new(),
        }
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
            STUCK.fetch_add(1, Ordering::SeqCst);
        }
        self.shutdown();
    }

    /// Called by the worker thread as it exits.
    pub fn finished(&self) {
        if let Ok(mut life) = self.life.lock() {
            if *life == Life::Abandoned {
                STUCK.fetch_sub(1, Ordering::SeqCst);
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
            if self.stop.load(Ordering::SeqCst) != Stop::Shutdown.raw() {
                self.stop.store(0, Ordering::SeqCst);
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
                let _ = self.stop.compare_exchange(
                    0,
                    Stop::Cancel.raw(),
                    Ordering::SeqCst,
                    Ordering::SeqCst,
                );
                self.interrupt.interrupt();
                self.cancelled.notify_one();
                true
            }
            _ => false,
        }
    }

    /// Ends the session: stops whatever is running and refuses further work.
    pub fn shutdown(&self) {
        self.stop.store(Stop::Shutdown.raw(), Ordering::SeqCst);
        self.interrupt.interrupt();
    }

    /// Records a stop reason unless one is already set.
    pub fn record(&self, stop: Stop) {
        let _ = self
            .stop
            .compare_exchange(0, stop.raw(), Ordering::SeqCst, Ordering::SeqCst);
    }

    pub fn stopped(&self) -> Option<Stop> {
        Stop::from_raw(self.stop.load(Ordering::SeqCst))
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
