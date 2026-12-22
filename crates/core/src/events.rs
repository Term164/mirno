use mirno_contracts::ServiceEvent;
use std::{
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::sync::mpsc;

/// How many events a window may fall behind before senders wait for it.
const EVENT_BUFFER: usize = 1024;

struct Subscriber {
    id: u64,
    tx: mpsc::Sender<ServiceEvent>,
}

/// Fan-out to every open window. A window that stops listening is removed.
pub(crate) struct Hub {
    next_id: AtomicU64,
    subscribers: Mutex<Vec<Subscriber>>,
    /// Longest a slow window can hold up an event before it is dropped from the list.
    send_timeout: Duration,
}

impl Hub {
    pub(crate) fn new(send_timeout: Duration) -> Self {
        Self {
            next_id: AtomicU64::new(1),
            subscribers: Mutex::new(Vec::new()),
            send_timeout,
        }
    }

    pub(crate) fn subscribe(&self) -> mpsc::Receiver<ServiceEvent> {
        let (tx, rx) = mpsc::channel(EVENT_BUFFER);
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.lock().push(Subscriber { id, tx });
        rx
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Vec<Subscriber>> {
        self.subscribers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// True while at least one window can still receive events.
    pub(crate) fn has_listener(&self) -> bool {
        let mut guard = self.lock();
        guard.retain(|s| !s.tx.is_closed());
        !guard.is_empty()
    }

    pub(crate) async fn broadcast(&self, event: ServiceEvent) {
        let targets: Vec<(u64, mpsc::Sender<ServiceEvent>)> = {
            let mut guard = self.lock();
            guard.retain(|s| !s.tx.is_closed());
            guard.iter().map(|s| (s.id, s.tx.clone())).collect()
        };
        let mut dead = Vec::new();
        for (id, tx) in targets {
            match tx.send_timeout(event.clone(), self.send_timeout).await {
                Ok(()) => {}
                Err(_) => dead.push(id),
            }
        }
        if !dead.is_empty() {
            self.lock().retain(|s| !dead.contains(&s.id));
        }
    }

    pub(crate) fn close_all(&self) {
        self.lock().clear();
    }
}
