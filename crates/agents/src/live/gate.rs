use crate::ToolHost;
use async_trait::async_trait;
use mirno_contracts::{ServiceError, ToolCall, ToolOutput};
use std::{sync::Arc, time::Duration};
use tokio::sync::Semaphore;

/// Keeps what an agent says and what it does in order. Its words come through one pipe and its
/// tool calls through another, so a call waits until the words before it have been read.
pub(super) struct Gate {
    tools: Arc<dyn ToolHost>,
    announced: Semaphore,
    patience: Duration,
}

impl Gate {
    pub(super) fn new(tools: Arc<dyn ToolHost>, patience: Duration) -> Self {
        Self {
            tools,
            announced: Semaphore::new(0),
            patience,
        }
    }

    /// The agent has said that it is about to call a tool.
    pub(super) fn announce(&self) {
        self.announced.add_permits(1);
    }
}

#[async_trait]
impl ToolHost for Gate {
    async fn call(&self, call: ToolCall) -> Result<ToolOutput, ServiceError> {
        // Order is all this is about, so a call that was never announced goes on after a moment.
        if let Ok(Ok(permit)) = tokio::time::timeout(self.patience, self.announced.acquire()).await
        {
            permit.forget();
        }
        self.tools.call(call).await
    }
}
