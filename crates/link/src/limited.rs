//! How many calls one connection may have open, for every way a program reaches the tools.

use crate::ToolHost;
use mirno_contracts::{ServiceError, ToolCall, ToolOutput, ViewPage, ViewRequest, defaults::Link};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::sync::Semaphore;

/// Lets a few calls run at once and a few more wait. A call beyond that gets no [`Place`], so the
/// one who reads the calls can refuse it at once and has to write that answer before it reads on.
/// A program that never reads its answers is therefore held back and cannot fill the service.
pub struct Limited {
    host: Arc<dyn ToolHost>,
    running: Semaphore,
    open: AtomicUsize,
    open_max: usize,
}

/// One of the calls a connection may have open. It is kept until the answer has been written, and
/// counts until it is dropped.
pub struct Place {
    limited: Arc<Limited>,
}

impl Drop for Place {
    fn drop(&mut self) {
        self.limited.open.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Limited {
    #[must_use]
    pub fn new(host: Arc<dyn ToolHost>, limits: &Link) -> Arc<Self> {
        Arc::new(Self {
            host,
            running: Semaphore::new(limits.calls_per_connection_max),
            open: AtomicUsize::new(0),
            open_max: limits.calls_waiting_max,
        })
    }

    /// # Errors
    /// Returns the answer for a call that is one too many.
    pub fn reserve(self: &Arc<Self>) -> Result<Place, ServiceError> {
        if self.open.fetch_add(1, Ordering::SeqCst) >= self.open_max {
            self.open.fetch_sub(1, Ordering::SeqCst);
            return Err(ServiceError::calls_busy());
        }
        Ok(Place {
            limited: Arc::clone(self),
        })
    }
}

impl Place {
    /// Waits until the call may run.
    ///
    /// # Errors
    /// Returns the error of the call.
    pub async fn call(&self, call: ToolCall) -> Result<ToolOutput, ServiceError> {
        let _running = self.running().await?;
        self.limited.host.call(call).await
    }

    /// # Errors
    /// Returns the error of the request.
    pub async fn view(&self, request: ViewRequest) -> Result<ViewPage, ServiceError> {
        let _running = self.running().await?;
        self.limited.host.view(request).await
    }

    async fn running(&self) -> Result<tokio::sync::SemaphorePermit<'_>, ServiceError> {
        self.limited
            .running
            .acquire()
            .await
            .map_err(|_| ServiceError::calls_busy())
    }
}
