//! The messages of `codex app-server`, as far as Mirno needs them: JSON lines in both directions,
//! with requests from either side. Fields and notices that are not named here are skipped, so a
//! newer version can add more. Requests and kinds of work that are not named here are not.

use super::super::trouble::Trouble;
use mirno_contracts::{ServiceError, ToolOutput};
use serde::Deserialize;
use serde_json::{Value, json};

/// What an answer is made of when Codex has nothing but Mirno's tools.
const EXPECTED_ITEMS: [&str; 7] = [
    "userMessage",
    "agentMessage",
    "reasoning",
    "plan",
    "dynamicToolCall",
    "functionCallOutput",
    "contextCompaction",
];

/// What Codex tells about work it can only do with tools of its own, or with a hook of the person.
const UNEXPECTED_NOTICES: [&str; 6] = [
    "command/exec/",
    "hook/",
    "item/commandExecution/",
    "item/fileChange/",
    "item/mcpToolCall/",
    "process/",
];

#[derive(Debug, Deserialize)]
struct Line {
    id: Option<Value>,
    method: Option<String>,
    #[serde(default)]
    params: Value,
    result: Option<Value>,
}

/// A tool call. Codex waits until it is answered under this id.
#[derive(Debug, PartialEq)]
pub(super) struct Call {
    pub id: Value,
    pub tool: String,
    pub arguments: Value,
}

/// What a line means to Mirno.
#[derive(Debug, PartialEq)]
pub(super) enum Heard {
    /// The answer to a request of Mirno, or `None` when Codex refused it.
    Answer {
        id: u64,
        result: Option<Value>,
    },
    Call(Call),
    /// Codex uses or asks for something that it must not have.
    NotIsolated,
    Text(String),
    /// A new paragraph of speech begins.
    NewText,
    Finished(Result<(), Trouble>),
    Nothing,
}

/// Reads one line. Something that is not JSON is skipped: diagnostics can end up between messages.
pub(super) fn read(line: &str) -> Heard {
    let Ok(line) = serde_json::from_str::<Line>(line) else {
        tracing::debug!(bytes = line.len(), "a line from Codex was not understood");
        return Heard::Nothing;
    };
    match (line.method, line.id) {
        (Some(method), Some(id)) if method == "item/tool/call" => call(id, line.params),
        (Some(method), Some(_)) => {
            tracing::warn!(method, "Codex asked for something it cannot have");
            Heard::NotIsolated
        }
        (Some(method), None) => notice(&method, &line.params),
        (None, Some(id)) => id.as_u64().map_or(Heard::Nothing, |id| Heard::Answer {
            id,
            result: line.result,
        }),
        (None, None) => Heard::Nothing,
    }
}

fn call(id: Value, mut params: Value) -> Heard {
    // A group the model named is not looked at. Only the names of Mirno's tools lead anywhere.
    let Some(tool) = params["tool"].as_str().map(str::to_owned) else {
        return Heard::NotIsolated;
    };
    Heard::Call(Call {
        id,
        tool,
        arguments: params["arguments"].take(),
    })
}

fn notice(method: &str, params: &Value) -> Heard {
    if UNEXPECTED_NOTICES
        .iter()
        .any(|kind| method.starts_with(kind))
    {
        tracing::warn!(method, "Codex did something it cannot do");
        return Heard::NotIsolated;
    }
    match method {
        "item/agentMessage/delta" => params["delta"]
            .as_str()
            .map_or(Heard::Nothing, |text| Heard::Text(text.to_owned())),
        "item/started" | "item/completed" => {
            let kind = params["item"]["type"].as_str().unwrap_or_default();
            if !EXPECTED_ITEMS.contains(&kind) {
                tracing::warn!(kind, "Codex did something it cannot do");
                return Heard::NotIsolated;
            }
            if kind == "agentMessage" && method == "item/started" {
                Heard::NewText
            } else {
                Heard::Nothing
            }
        }
        "turn/completed" => Heard::Finished(outcome(&params["turn"])),
        _ => Heard::Nothing,
    }
}

fn outcome(turn: &Value) -> Result<(), Trouble> {
    if turn["status"] == "completed" {
        return Ok(());
    }
    Err(trouble(&turn["error"]["codexErrorInfo"]))
}

/// Either a word, or an object with one name and the status the service answered with.
fn trouble(info: &Value) -> Trouble {
    if let Some(cause) = info.as_object().and_then(|info| info.values().next()) {
        return match cause.get("httpStatusCode") {
            None => Trouble::Unknown,
            Some(Value::Null) => Trouble::Unreachable,
            Some(status) => status
                .as_u64()
                .and_then(|status| u16::try_from(status).ok())
                .map_or(Trouble::Unknown, Trouble::from_status),
        };
    }
    match info.as_str().unwrap_or_default() {
        "unauthorized" => Trouble::SignedOut,
        "usageLimitExceeded"
        | "rateLimitExceeded"
        | "apiKeySpendLimitExceeded"
        | "projectSpendLimitExceeded"
        | "organizationSpendLimitExceeded"
        | "gatewaySpendLimitExceeded" => Trouble::LimitReached,
        "serverOverloaded"
        | "internalServerError"
        | "policyCapacityUnavailable"
        | "flexUnavailable" => Trouble::Overloaded,
        "contextWindowExceeded" | "sessionBudgetExceeded" => Trouble::TooLong,
        "modelNotFound" => Trouble::NoSuchModel,
        "cyberPolicy" | "bioPolicy" | "misalignmentPolicyViolation" | "inferenceHookDenied" => {
            Trouble::Declined
        }
        _ => Trouble::Unknown,
    }
}

/// The line that answers a call. The model gets text and nothing else.
pub(super) fn answer(id: &Value, result: Result<ToolOutput, ServiceError>) -> String {
    let (text, success) = match result {
        Ok(output) => (output.text, true),
        Err(error) => (error.message, false),
    };
    let items = json!([{ "type": "inputText", "text": text }]);
    json!({ "id": id, "result": { "contentItems": items, "success": success } }).to_string()
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    fn notified(method: &str, params: Value) -> Heard {
        read(&json!({ "method": method, "params": params }).to_string())
    }

    #[test]
    fn only_a_call_of_a_tool_is_a_request_codex_may_make() {
        let request = |method: &str, params: Value| {
            read(&json!({ "id": 7, "method": method, "params": params }).to_string())
        };
        let ours = json!({ "tool": "list_targets", "namespace": null, "arguments": {} });
        assert_eq!(
            request("item/tool/call", ours),
            Heard::Call(Call {
                id: json!(7),
                tool: "list_targets".to_owned(),
                arguments: json!({})
            })
        );
        assert_eq!(request("item/tool/call", json!({})), Heard::NotIsolated);
        for method in [
            "item/commandExecution/requestApproval",
            "item/fileChange/requestApproval",
            "item/permissions/requestApproval",
            "item/tool/requestUserInput",
            "mcpServer/elicitation/request",
            "account/chatgptAuthTokens/refresh",
            "execCommandApproval",
            "something/new",
        ] {
            assert_eq!(request(method, json!({})), Heard::NotIsolated, "{method}");
        }
    }

    #[test]
    fn work_that_is_not_with_our_tools_is_noticed() {
        let started = |kind: &str| notified("item/started", json!({ "item": { "type": kind } }));
        assert_eq!(started("agentMessage"), Heard::NewText);
        assert_eq!(started("dynamicToolCall"), Heard::Nothing);
        for kind in [
            "commandExecution",
            "fileChange",
            "mcpToolCall",
            "webSearch",
            "collabAgentToolCall",
            "somethingNew",
        ] {
            assert_eq!(started(kind), Heard::NotIsolated, "{kind}");
        }
        for method in [
            "hook/started",
            "item/commandExecution/outputDelta",
            "process/outputDelta",
        ] {
            assert_eq!(notified(method, json!({})), Heard::NotIsolated, "{method}");
        }
    }

    #[test]
    fn a_failure_is_one_of_those_mirno_has_words_for() {
        let ended = |info: Value| {
            notified(
                "turn/completed",
                json!({ "turn": { "status": "failed", "error": {
                    "message": "person@example.com", "codexErrorInfo": info
                }}}),
            )
        };
        for (info, expected) in [
            (json!("usageLimitExceeded"), Trouble::LimitReached),
            (json!("unauthorized"), Trouble::SignedOut),
            (json!("cyberPolicy"), Trouble::Declined),
            (json!("modelNotFound"), Trouble::NoSuchModel),
            (
                json!({ "httpConnectionFailed": { "httpStatusCode": 401 } }),
                Trouble::SignedOut,
            ),
            (
                json!({ "responseStreamDisconnected": { "httpStatusCode": 503 } }),
                Trouble::Overloaded,
            ),
            (
                json!({ "responseStreamConnectionFailed": { "httpStatusCode": null } }),
                Trouble::Unreachable,
            ),
            (
                json!({ "activeTurnNotSteerable": { "turnKind": "review" } }),
                Trouble::Unknown,
            ),
            (json!("somethingNew"), Trouble::Unknown),
            (Value::Null, Trouble::Unknown),
        ] {
            assert_eq!(
                ended(info.clone()),
                Heard::Finished(Err(expected)),
                "{info}"
            );
        }
        let interrupted = json!({ "turn": { "status": "interrupted", "error": null } });
        assert_eq!(
            notified("turn/completed", interrupted),
            Heard::Finished(Err(Trouble::Unknown))
        );
        let done = json!({ "turn": { "status": "completed", "error": null } });
        assert_eq!(notified("turn/completed", done), Heard::Finished(Ok(())));
    }

    #[test]
    fn what_is_not_known_is_skipped() {
        for line in [
            "",
            "warning: something",
            "{}",
            r#"{"id":"text","result":{}}"#,
            r#"{"method":"item/reasoning/textDelta","params":{"delta":"secret"}}"#,
            r#"{"method":"error","params":{"error":{"message":"SENTINEL"},"willRetry":true}}"#,
        ] {
            assert_eq!(read(line), Heard::Nothing, "{line}");
        }
    }
}
