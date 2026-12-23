use super::wire::{self, Call};
use crate::ToolHost;
use mirno_contracts::{ErrorCode, ServiceError, ToolCall, ToolOutput, defaults};
use mirno_link::Limited;
use serde_json::Value;
use std::sync::Arc;
use tokio::task::JoinSet;

/// The tool calls of one answer. They run beside each other, with the limits that calls over the
/// private link have, and dropping this drops them all.
pub(super) struct Calls {
    tools: Arc<dyn ToolHost>,
    open: JoinSet<String>,
}

async fn run(tools: Arc<dyn ToolHost>, call: &Call) -> Result<ToolOutput, ServiceError> {
    let arguments = match &call.arguments {
        Value::Null => None,
        Value::Object(arguments) => Some(arguments),
        _ => {
            return Err(ServiceError::new(
                ErrorCode::InvalidRequest,
                format!("The arguments of {} have to be an object.", call.tool),
            ));
        }
    };
    let wanted = ToolCall::from_parts(&call.tool, arguments)?;
    tools.call(wanted).await
}

impl Calls {
    pub(super) fn new(tools: Arc<dyn ToolHost>) -> Self {
        Self {
            tools: Arc::new(Limited::new(tools, &defaults().link)),
            open: JoinSet::new(),
        }
    }

    pub(super) fn start(&mut self, call: Call) {
        let tools = Arc::clone(&self.tools);
        self.open.spawn(async move {
            let result = run(tools, &call).await;
            wire::answer(&call.id, result)
        });
    }

    /// The line that answers the next call to finish. Waits for ever when none is open. `None` when
    /// a call broke down, and Codex would wait for its answer in vain.
    pub(super) async fn answered(&mut self) -> Option<String> {
        match self.open.join_next().await {
            Some(answer) => answer
                .inspect_err(|error| tracing::error!(%error, "a tool call broke down"))
                .ok(),
            None => std::future::pending().await,
        }
    }

    /// Ends every call and returns once none is left.
    pub(super) async fn end(mut self) {
        self.open.shutdown().await;
    }
}
