//! How many calls one connection may have open, for every way a program reaches the tools.

use crate::ToolHost;
use async_trait::async_trait;
use mirno_contracts::{ServiceError, ToolCall, ToolOutput, ViewPage, ViewRequest, defaults::Link};
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use tokio::sync::Semaphore;

/// Lets a few calls run at once and a few more wait. Any call beyond that is refused at once, so
/// one program cannot fill the service with calls that will never be answered.
pub struct Limited {
    host: Arc<dyn ToolHost>,
    places: Semaphore,
    open: AtomicUsize,
    open_max: usize,
}

/// Counts one call as open until it ends or is dropped.
struct Open<'a>(&'a AtomicUsize);

impl Drop for Open<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Limited {
    #[must_use]
    pub fn new(host: Arc<dyn ToolHost>, limits: &Link) -> Self {
        Self {
            host,
            places: Semaphore::new(limits.calls_per_connection_max),
            open: AtomicUsize::new(0),
            open_max: limits.calls_waiting_max,
        }
    }

    /// Waits for a place, unless too many calls are open already.
    async fn admit(&self) -> Result<(Open<'_>, tokio::sync::SemaphorePermit<'_>), ServiceError> {
        if self.open.fetch_add(1, Ordering::SeqCst) >= self.open_max {
            self.open.fetch_sub(1, Ordering::SeqCst);
            return Err(ServiceError::calls_busy());
        }
        let open = Open(&self.open);
        let place = self
            .places
            .acquire()
            .await
            .map_err(|_| ServiceError::calls_busy())?;
        Ok((open, place))
    }
}

#[async_trait]
impl ToolHost for Limited {
    async fn call(&self, call: ToolCall) -> Result<ToolOutput, ServiceError> {
        let _held = self.admit().await?;
        self.host.call(call).await
    }

    async fn view(&self, request: ViewRequest) -> Result<ViewPage, ServiceError> {
        let _held = self.admit().await?;
        self.host.view(request).await
    }

    async fn left(&self) {
        self.host.left().await;
    }
}
