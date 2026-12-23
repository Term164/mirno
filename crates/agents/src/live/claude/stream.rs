//! The lines Claude Code writes with `--output-format stream-json`, as far as Mirno needs them.
//! Kinds and fields that are not named here are skipped, so a newer version can add more.

use mirno_contracts::{ErrorCode, NextAction, ServiceError};
use serde::Deserialize;

/// The name Mirno's tools are registered under.
pub(super) const SERVER: &str = "mirno";
const TOOL_PREFIX: &str = "mcp__mirno__";

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Line {
    System(System),
    StreamEvent {
        event: StreamEvent,
    },
    Result(Finish),
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
struct System {
    subtype: String,
    /// `None` when a version stops telling. That is not the same as having no tools.
    tools: Option<Vec<String>>,
    mcp_servers: Option<Vec<McpServer>>,
}

#[derive(Debug, Deserialize)]
struct McpServer {
    name: String,
    status: String,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum StreamEvent {
    ContentBlockStart {
        content_block: Block,
    },
    ContentBlockDelta {
        delta: Delta,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Block {
    Text,
    ToolUse {
        name: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum Delta {
    TextDelta {
        text: String,
    },
    #[serde(other)]
    Other,
}

#[derive(Debug, Deserialize)]
pub(super) struct Finish {
    subtype: String,
    /// Can be set although `subtype` says "success".
    #[serde(default)]
    is_error: bool,
    api_error_status: Option<u16>,
}

/// What a line means to Mirno.
#[derive(Debug, PartialEq)]
pub(super) enum Heard {
    /// The session began, with exactly Mirno's tools.
    Ready,
    /// The session has something it must not have, or lacks Mirno's tools.
    NotIsolated(ServiceError),
    Text(String),
    /// A new paragraph of speech begins.
    NewText,
    ToolAnnounced,
    Finished(Result<(), ServiceError>),
    Nothing,
}

fn unavailable(message: &str) -> ServiceError {
    ServiceError::new(ErrorCode::ProviderUnavailable, message)
}

impl System {
    /// Trusted only when the program itself lists Mirno's tools and nothing else.
    fn check(&self) -> Heard {
        let (Some(tools), Some(servers)) = (&self.tools, &self.mcp_servers) else {
            return Heard::NotIsolated(unavailable(
                "This version of Claude Code does not say which tools it has, so Mirno stopped it.",
            ));
        };
        if tools.iter().any(|tool| !tool.starts_with(TOOL_PREFIX))
            || servers.iter().any(|server| server.name != SERVER)
        {
            return Heard::NotIsolated(unavailable(
                "Claude Code started with tools that are not Mirno's, so Mirno stopped it.",
            ));
        }
        if tools.is_empty() || !servers.iter().any(|server| server.status == "connected") {
            return Heard::NotIsolated(
                unavailable("Claude Code could not reach Mirno's tools. Try again.")
                    .with_action(NextAction::Retry),
            );
        }
        Heard::Ready
    }
}

impl Finish {
    /// The program's own text can hold account details or an address, so it is not repeated.
    fn outcome(&self) -> Result<(), ServiceError> {
        if self.subtype == "success" && !self.is_error {
            return Ok(());
        }
        Err(match self.api_error_status {
            Some(401 | 403) => unavailable("Claude Code is not signed in, or its sign-in has ended. Sign in to it in its own app, then try again.")
                .with_action(NextAction::OpenProviderSetup),
            Some(429) => unavailable("Your Claude Code usage limit is reached. Try again later, or choose another model."),
            Some(500..) => unavailable("Claude Code's service is not answering right now. Try again in a moment.")
                .with_action(NextAction::Retry),
            _ => unavailable("Claude Code stopped with an error. Try again.").with_action(NextAction::Retry),
        })
    }
}

/// Reads one line. Something that is not JSON is skipped: diagnostics can end up between messages.
pub(super) fn read(line: &str) -> Heard {
    let Ok(line) = serde_json::from_str::<Line>(line) else {
        tracing::debug!(
            bytes = line.len(),
            "a line from Claude Code was not understood"
        );
        return Heard::Nothing;
    };
    match line {
        Line::System(system) if system.subtype == "init" => system.check(),
        Line::StreamEvent { event } => match event {
            StreamEvent::ContentBlockStart { content_block } => match content_block {
                Block::Text => Heard::NewText,
                Block::ToolUse { name } if name.starts_with(TOOL_PREFIX) => Heard::ToolAnnounced,
                Block::ToolUse { .. } | Block::Other => Heard::Nothing,
            },
            StreamEvent::ContentBlockDelta {
                delta: Delta::TextDelta { text },
            } => Heard::Text(text),
            StreamEvent::ContentBlockDelta { .. } | StreamEvent::Other => Heard::Nothing,
        },
        Line::Result(finish) => Heard::Finished(finish.outcome()),
        Line::System(_) | Line::Other => Heard::Nothing,
    }
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn init(tools: Value, servers: Value) -> Heard {
        read(
            &json!({ "type": "system", "subtype": "init", "tools": tools, "mcp_servers": servers })
                .to_string(),
        )
    }

    fn connected() -> Value {
        json!([{ "name": "mirno", "status": "connected", "source": "dynamic" }])
    }

    #[test]
    fn only_a_session_with_just_our_tools_is_trusted() {
        assert_eq!(
            init(json!(["mcp__mirno__list_targets"]), connected()),
            Heard::Ready
        );
        for (tools, servers) in [
            (json!(["mcp__mirno__list_targets", "Bash"]), connected()),
            (json!(["mcp__mirno2__list_targets"]), connected()),
            (json!([]), connected()),
            (json!([]), json!([])),
            (
                json!(["mcp__mirno__list_targets"]),
                json!([{ "name": "mirno", "status": "failed" }]),
            ),
            (
                json!(["mcp__mirno__list_targets"]),
                json!([{ "name": "mirno", "status": "connected" }, { "name": "mail", "status": "pending" }]),
            ),
            (Value::Null, connected()),
            (json!(["mcp__mirno__list_targets"]), Value::Null),
        ] {
            let heard = init(tools.clone(), servers.clone());
            assert!(matches!(heard, Heard::NotIsolated(_)), "{tools} {servers}");
        }
    }

    #[test]
    fn a_success_with_an_error_flag_is_a_failure() {
        let result = |is_error: bool, status: Value| {
            read(
                &json!({
                    "type": "result", "subtype": "success", "is_error": is_error,
                    "api_error_status": status, "result": "SENTINEL person@example.com"
                })
                .to_string(),
            )
        };
        assert_eq!(result(false, Value::Null), Heard::Finished(Ok(())));
        for status in [Value::Null, json!(401), json!(429), json!(529)] {
            let Heard::Finished(Err(error)) = result(true, status) else {
                panic!("not a failure");
            };
            assert_eq!(error.code, ErrorCode::ProviderUnavailable);
            assert!(!error.message.contains("SENTINEL"));
        }
    }

    #[test]
    fn what_is_not_known_is_skipped() {
        for line in [
            "",
            "warning: something",
            r#"{"type":"rate_limit_event","x":1}"#,
            r#"{"type":"system","subtype":"thinking_tokens"}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_delta","delta":{"type":"thinking_delta","thinking":"secret"}}}"#,
            r#"{"type":"stream_event","event":{"type":"content_block_start","content_block":{"type":"tool_use","name":"Bash"}}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"said twice"}]}}"#,
        ] {
            assert_eq!(read(line), Heard::Nothing, "{line}");
        }
    }
}
