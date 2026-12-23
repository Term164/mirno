use super::wire::{self, Call};
use crate::ToolHost;
use mirno_contracts::{ErrorCode, ServiceError, ToolCall, ToolOutput, defaults};
use serde_json::Value;
use std::sync::Arc;
use tokio::{sync::Semaphore, task::JoinSet};

/// The tool calls of one answer. They run beside each other, with the limits that calls over the
/// private link have, and dropping this drops them all.
pub(super) struct Calls {
    tools: Arc<dyn ToolHost>,
    places: Arc<Semaphore>,
    open: JoinSet<String>,
}

async fn run(
    tools: Arc<dyn ToolHost>,
    places: Arc<Semaphore>,
    call: &Call,
) -> Result<ToolOutput, ServiceError> {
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
    let _place = places.acquire_owned().await;
    tools.call(wanted).await
}

impl Calls {
    pub(super) fn new(tools: Arc<dyn ToolHost>) -> Self {
        Self {
            tools,
            places: Arc::new(Semaphore::new(defaults().link.calls_per_connection_max)),
            open: JoinSet::new(),
        }
    }

    pub(super) fn start(&mut self, call: Call) {
        let full = self.open.len() >= defaults().link.calls_waiting_max;
        let (tools, places) = (Arc::clone(&self.tools), Arc::clone(&self.places));
        self.open.spawn(async move {
            let result = if full {
                Err(ServiceError::new(
                    ErrorCode::Busy,
                    "Too many calls are open at once. Wait for one to finish.",
                ))
            } else {
                run(tools, places, &call).await
            };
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
