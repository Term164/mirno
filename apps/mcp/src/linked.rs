//! The tools of the running app, reached over its private link.
//!
//! Mirno gives the program that starts this server a key in the environment. The key decides who
//! is calling and what it may see. This side only passes calls on.

use crate::{source::Source, tools::error_result};
use async_trait::async_trait;
use mirno_contracts::{ErrorCode, ServiceError, ToolCall, defaults, tool_definitions};
use mirno_link::{Client, ConnectError, KEY_VARIABLE, SOCKET_VARIABLE};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

#[derive(Debug)]
pub struct Linked {
    link: Result<Client, ServiceError>,
}

impl Linked {
    /// `None` when this server was not started by Mirno.
    pub async fn from_environment() -> Option<Self> {
        let socket = PathBuf::from(std::env::var_os(SOCKET_VARIABLE)?);
        let key = std::env::var(KEY_VARIABLE).ok()?;
        let link = Client::connect(&socket, &key, defaults())
            .await
            .map_err(|error| match error {
                ConnectError::NotRunning => {
                    ServiceError::new(ErrorCode::AppNotRunning, "Mirno is not running.")
                }
                ConnectError::Refused(error) => error,
            });
        if let Err(error) = &link {
            tracing::warn!(code = ?error.code, "no link to Mirno");
        }
        Some(Self { link })
    }
}

/// The call as the service takes it. The cause names the argument that is wrong.
fn to_call(name: &str, arguments: Option<&Map<String, Value>>) -> Result<ToolCall, ServiceError> {
    let arguments = arguments.cloned().unwrap_or_default();
    serde_json::from_value(json!({ "tool": name, "arguments": arguments })).map_err(|error| {
        ServiceError::new(
            ErrorCode::InvalidRequest,
            format!("The arguments of {name} are not right: {error}."),
        )
    })
}

#[async_trait]
impl Source for Linked {
    fn instructions(&self) -> &'static str {
        "Mirno gives you databases a person chose. Call list_targets first."
    }

    fn definitions(&self, _ui: bool) -> Vec<Value> {
        tool_definitions()
            .iter()
            .map(|tool| {
                json!({
                    "name": tool.name,
                    "description": tool.description,
                    "inputSchema": tool.input_schema,
                    "annotations": {
                        "readOnlyHint": true,
                        "destructiveHint": false,
                        "openWorldHint": false
                    }
                })
            })
            .collect()
    }

    async fn call(
        &self,
        name: &str,
        arguments: Option<&Map<String, Value>>,
        _ui: bool,
    ) -> Option<Value> {
        if !tool_definitions().iter().any(|tool| tool.name == name) {
            return None;
        }
        let answer = match (&self.link, to_call(name, arguments)) {
            (Err(error), _) => Err(error.clone()),
            (_, Err(error)) => Err(error),
            (Ok(link), Ok(call)) => link.call(call).await,
        };
        Some(match answer {
            // Text only. Hosts hand `structuredContent` to the model as well.
            Ok(text) => json!({ "content": [{ "type": "text", "text": text }] }),
            Err(error) => error_result(&error),
        })
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_checked_before_they_are_sent() {
        assert_eq!(
            to_call("list_targets", None).unwrap(),
            ToolCall::ListTargets {}
        );
        let extra = json!({ "force": true });
        for (name, arguments) in [
            ("list_targets", extra.as_object()),
            ("run_read_query", None),
        ] {
            let error = to_call(name, arguments).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest);
        }
    }

    #[tokio::test]
    async fn without_the_app_every_tool_says_so() {
        let linked = Linked {
            link: Err(ServiceError::new(
                ErrorCode::AppNotRunning,
                "Mirno is not running.",
            )),
        };
        let out = linked.call("list_targets", None, true).await.unwrap();
        assert_eq!(out["isError"], true);
        assert!(linked.call("approve_change", None, true).await.is_none());
    }
}
