//! The tool surface, independent of the protocol library so it can be tested directly.
//!
//! There is no approve, commit, credential or grant tool, and none can be added here by accident:
//! the list of names is fixed in [`TOOL_NAMES`] and a test checks it.

use crate::backend::Backend;
use crate::payload::{summary, target_label};
use crate::view::{self, READ_VIEW, SHOW_RESULT};
use mirno_contracts::{ErrorCode, ServiceError, ViewChoice, ViewTicket};
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const LIST_TARGETS: &str = "list_targets";
/// Every tool this server offers.
pub const TOOL_NAMES: [&str; 3] = [LIST_TARGETS, SHOW_RESULT, READ_VIEW];

/// Tool definitions for `tools/list`.
#[must_use]
pub fn definitions(backend: &dyn Backend) -> Vec<Value> {
    let known = backend.known_results();
    let mut result_id = json!({
        "type": "string",
        "description": "Handle of the result to show.",
    });
    let mut handles_note = String::new();
    if !known.is_empty() {
        result_id["enum"] = json!(known);
        handles_note = format!(" Results you can show: {}.", known.join(", "));
    }
    let show = json!({
        "name": SHOW_RESULT,
        "title": "Show result",
        "description": format!(
            "Show a stored query result in Mirno as a table or chart. The values appear in the Mirno view and are not returned to you.{handles_note}"
        ),
        "inputSchema": {
            "type": "object",
            "properties": {
                "resultId": result_id,
                "view": {
                    "type": "string",
                    "enum": ["table", "chart"],
                    "description": "Which view to open first. Defaults to the chart when the result has one."
                }
            },
            "required": ["resultId"],
            "additionalProperties": false
        },
        "annotations": { "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false }
    });
    let list = json!({
        "name": LIST_TARGETS,
        "title": "List targets",
        "description": "List the database targets Mirno offers, with each target's environment and permission. Returns names and labels only.",
        "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
        "annotations": { "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false }
    });
    view::with_view(vec![list, show])
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ShowArgs {
    result_id: String,
    view: Option<ViewChoice>,
}

/// Runs a tool. Returns the `CallToolResult` as JSON, or `None` when the tool does not exist.
/// Failures a person or a model can act on come back as an error result, not a protocol error.
#[must_use]
pub fn call(
    backend: &dyn Backend,
    name: &str,
    arguments: Option<&Map<String, Value>>,
) -> Option<Value> {
    let outcome = match name {
        LIST_TARGETS => list_targets(backend, arguments),
        SHOW_RESULT => show_result(backend, arguments),
        READ_VIEW => read_view(backend, arguments),
        _ => return None,
    };
    Some(outcome.unwrap_or_else(|error| error_result(&error)))
}

/// Only the code and the sentence. A service error may also name a next step inside the app, which
/// means nothing to an agent host.
#[must_use]
pub fn error_result(error: &ServiceError) -> Value {
    json!({
        "content": [{ "type": "text", "text": error.message }],
        "structuredContent": { "error": { "code": error.code, "message": error.message } },
        "isError": true
    })
}

fn invalid(message: impl Into<String>) -> ServiceError {
    ServiceError::new(ErrorCode::InvalidRequest, message)
}

fn list_targets(
    backend: &dyn Backend,
    arguments: Option<&Map<String, Value>>,
) -> Result<Value, ServiceError> {
    if arguments.is_some_and(|a| !a.is_empty()) {
        return Err(invalid("list_targets takes no arguments."));
    }
    let targets = backend.targets()?;
    let sample = targets.iter().any(|t| t.sample);
    let lines: Vec<String> = targets
        .iter()
        .map(|t| format!("{} ({})", t.view.name, target_label(&t.view)))
        .collect();
    let views: Vec<Value> = targets
        .iter()
        .map(|t| {
            json!({
                "connectionId": t.connection_id,
                "name": t.view.name,
                "project": t.view.project,
                "environment": t.view.environment,
                "permission": t.view.permission,
                "dialect": t.dialect,
                "label": target_label(&t.view),
            })
        })
        .collect();
    let text = format!(
        "{}{} {}: {}.",
        if sample { "Sample data. " } else { "" },
        lines.len(),
        if lines.len() == 1 {
            "target"
        } else {
            "targets"
        },
        lines.join("; ")
    );
    Ok(json!({
        "content": [{ "type": "text", "text": text }],
        "structuredContent": { "sample": sample, "targets": views }
    }))
}

/// Sample data needs no protection, so its ticket is what was asked for.
fn ticket_for(handle: &str, choice: ViewChoice) -> ViewTicket {
    let choice = match choice {
        ViewChoice::Table => "table",
        ViewChoice::Chart => "chart",
    };
    ViewTicket(format!("{handle}:{choice}"))
}

fn show_result(
    backend: &dyn Backend,
    arguments: Option<&Map<String, Value>>,
) -> Result<Value, ServiceError> {
    let arguments = Value::Object(arguments.cloned().unwrap_or_default());
    let args: ShowArgs = serde_json::from_value(arguments).map_err(|e| {
        invalid(format!(
            "show_result needs a resultId and may take a view. {e}"
        ))
    })?;
    let page = backend.result(&args.result_id)?;
    if args.view == Some(ViewChoice::Chart) && page.result.chart.is_none() {
        return Err(invalid("This result has no chart. Ask for the table."));
    }
    let ticket = ticket_for(&args.result_id, args.view.unwrap_or(page.result.view));
    Ok(view::answer(&summary(&page), Some(&ticket)))
}

fn read_view(
    backend: &dyn Backend,
    arguments: Option<&Map<String, Value>>,
) -> Result<Value, ServiceError> {
    let request = view::request(arguments)?;
    let handle = request.ticket.as_str().split(':').next();
    let mut page = backend.result(handle.unwrap_or_default())?;
    if request.page >= page.pages {
        return Err(invalid("That page does not exist."));
    }
    if request.ticket == ticket_for(handle.unwrap_or_default(), ViewChoice::Table) {
        page.result.view = ViewChoice::Table;
    }
    Ok(view::page(&page))
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;
    use crate::{backend::Offline, demo::Demo};

    fn args(value: Value) -> Map<String, Value> {
        value.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn tool_names_are_fixed_and_unprivileged() {
        assert_eq!(TOOL_NAMES, [LIST_TARGETS, SHOW_RESULT, READ_VIEW]);
        for name in TOOL_NAMES {
            for word in ["approve", "commit", "credential", "grant", "write"] {
                assert!(!name.contains(word), "{name}");
            }
        }
        let names: Vec<String> = definitions(&Demo)
            .iter()
            .filter_map(|d| d["name"].as_str().map(str::to_owned))
            .collect();
        assert_eq!(names, TOOL_NAMES);
    }

    #[test]
    fn offline_every_tool_is_app_not_running() {
        for (name, a) in [
            (LIST_TARGETS, json!({})),
            (SHOW_RESULT, json!({ "resultId": "x" })),
            (READ_VIEW, json!({ "ticket": "x" })),
        ] {
            let out = call(&Offline, name, Some(&args(a))).expect("known tool");
            assert_eq!(out["isError"], true);
            assert_eq!(out["structuredContent"]["error"]["code"], "APP_NOT_RUNNING");
        }
    }

    #[test]
    fn unknown_tool_is_none() {
        assert!(call(&Demo, "approve_change", None).is_none());
    }

    #[test]
    fn an_answer_carries_a_ticket_and_the_page_no_visible_row() {
        let call = |name, a| call(&Demo, name, Some(&args(a))).expect("known");
        let shown = call(SHOW_RESULT, json!({ "resultId": "sample_accounts" }));
        assert!(!shown.to_string().contains("SENTINEL"));
        assert!(shown.get("structuredContent").is_none());

        let ticket = &shown["_meta"][view::TICKET_META_KEY];
        let mut read = call(READ_VIEW, json!({ "ticket": ticket }));
        let page = read["_meta"][view::PAGE_META_KEY].take();
        assert!(page["rows"].to_string().contains("SENTINEL"));
        assert!(!read.to_string().contains("SENTINEL"));
        assert!(read.get("structuredContent").is_none());
    }

    #[test]
    fn the_ticket_keeps_what_was_asked_for() {
        for (view, expected) in [(None, "chart"), (Some("table"), "table")] {
            let shown = json!({ "resultId": "sample_signup_change", "view": view });
            let shown = call(&Demo, SHOW_RESULT, Some(&args(shown))).expect("known");
            let ticket = &shown["_meta"][view::TICKET_META_KEY];
            let read = json!({ "ticket": ticket });
            let read = call(&Demo, READ_VIEW, Some(&args(read))).expect("known");
            let page = &read["_meta"][view::PAGE_META_KEY];
            assert_eq!(page["result"]["view"], expected);
        }
    }

    #[test]
    fn bad_input_is_a_tool_error() {
        for a in [
            json!({}),
            json!({ "resultId": 3 }),
            json!({ "resultId": "sample_accounts", "x": 1 }),
            json!({ "resultId": "nope" }),
        ] {
            let out = call(&Demo, SHOW_RESULT, Some(&args(a))).expect("known");
            assert_eq!(out["isError"], true);
        }
    }
}
