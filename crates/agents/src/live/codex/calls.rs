use super::wire::{self, Call};
use crate::ToolHost;
use mirno_contracts::{ErrorCode, ServiceError, ToolCall, ToolOutput, defaults};
use mirno_link::{Limited, Place};
use serde_json::Value;
use std::sync::Arc;
use tokio::task::JoinSet;

/// The tool calls of one answer. They run beside each other, with the limits that calls over the
/// private link have, and dropping this drops them all.
pub(super) struct Calls {
    limited: Arc<Limited>,
    /// Each answer keeps its place until it is taken, so what waits to be written is bounded.
    open: JoinSet<(String, Place)>,
}

async fn run(place: &Place, call: &Call) -> Result<ToolOutput, ServiceError> {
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
    place.call(wanted).await
}

impl Calls {
    pub(super) fn new(tools: Arc<dyn ToolHost>) -> Self {
        Self {
            limited: Limited::new(tools, &defaults().link),
            open: JoinSet::new(),
        }
    }

    /// Starts the call. One too many is not started, and its answer is returned to be written at
    /// once, before anything more is read from Codex.
    pub(super) fn start(&mut self, call: Call) -> Option<String> {
        let place = match self.limited.reserve() {
            Ok(place) => place,
            Err(error) => return Some(wire::answer(&call.id, Err(error))),
        };
        self.open.spawn(async move {
            let result = run(&place, &call).await;
            (wire::answer(&call.id, result), place)
        });
        None
    }

    /// The line that answers the next call to finish. Waits for ever when none is open. `None` when
    /// a call broke down, and Codex would wait for its answer in vain.
    pub(super) async fn answered(&mut self) -> Option<String> {
        match self.open.join_next().await {
            Some(answer) => answer
                // The text of a panic can quote a row, so it is not written down.
                .inspect_err(|join| {
                    tracing::error!(panicked = join.is_panic(), "a tool call broke down");
                })
                .ok()
                .map(|(line, _place)| line),
            None => std::future::pending().await,
        }
    }

    /// Ends every call and returns once none is left.
    pub(super) async fn end(mut self) {
        self.open.shutdown().await;
    }
}
