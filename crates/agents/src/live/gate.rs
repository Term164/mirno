use crate::ToolHost;
use async_trait::async_trait;
use mirno_contracts::{ErrorCode, ServiceError, ToolCall, ToolOutput};
use std::{sync::Arc, time::Duration};
use tokio::sync::{Semaphore, watch};

/// Stands between an agent and the tools of its answer.
///
/// No call passes before the session is trusted, however long that takes. A session that never is
/// loses its key, which ends the calls that wait here.
///
/// It also keeps what an agent says and what it does in order. Its words come through one pipe and
/// its calls through another, so a call waits until the words before it have been read.
pub(super) struct Gate {
    tools: Arc<dyn ToolHost>,
    trusted: watch::Sender<bool>,
    announced: Semaphore,
    patience: Duration,
}

impl Gate {
    pub(super) fn new(tools: Arc<dyn ToolHost>, patience: Duration) -> Self {
        Self {
            tools,
            trusted: watch::Sender::new(false),
            announced: Semaphore::new(0),
            patience,
        }
    }

    /// The session has shown that it has these tools and no others.
    pub(super) fn trust(&self) {
        self.trusted.send_replace(true);
    }

    pub(super) fn is_trusted(&self) -> bool {
        *self.trusted.borrow()
    }

    /// The agent has said that it is about to call a tool.
    pub(super) fn announce(&self) {
        self.announced.add_permits(1);
    }
}

#[async_trait]
impl ToolHost for Gate {
    async fn call(&self, call: ToolCall) -> Result<ToolOutput, ServiceError> {
        if self.trusted.subscribe().wait_for(|yes| *yes).await.is_err() {
            return Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "Mirno has not confirmed what this session can do.",
            ));
        }
        // From here on it is only about order, so a call that was never announced goes on after a moment.
        if let Ok(Ok(permit)) = tokio::time::timeout(self.patience, self.announced.acquire()).await
        {
            permit.forget();
        }
        self.tools.call(call).await
    }
}
