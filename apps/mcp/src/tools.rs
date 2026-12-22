//! The tool surface, independent of the protocol library so it can be tested directly.
//!
//! There is no approve, commit, credential or grant tool, and none can be added here by accident:
//! the list of names is fixed in [`TOOL_NAMES`] and a test checks it.

use crate::backend::Backend;
use crate::payload::{ROWS_META_KEY, target_label};
use crate::view;
use mirno_contracts::{ErrorCode, ServiceError, ViewChoice};
use serde::Deserialize;
use serde_json::{Map, Value, json};

pub const LIST_TARGETS: &str = "list_targets";
pub const SHOW_RESULT: &str = "show_result";
/// Every tool this server offers.
pub const TOOL_NAMES: [&str; 2] = [LIST_TARGETS, SHOW_RESULT];

/// Tool definitions for `tools/list`. UI metadata is added only when the host offers MCP Apps.
#[must_use]
pub fn definitions(backend: &dyn Backend, ui: bool) -> Vec<Value> {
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
    let mut show = json!({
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
    if ui {
        show["_meta"] = json!({
            "ui": { "resourceUri": view::URI, "visibility": ["model", "app"] },
            "ui/resourceUri": view::URI
        });
    }
    let list = json!({
        "name": LIST_TARGETS,
        "title": "List targets",
        "description": "List the database targets Mirno offers, with each target's environment and permission. Returns names and labels only.",
        "inputSchema": { "type": "object", "properties": {}, "additionalProperties": false },
        "annotations": { "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false }
    });
    vec![list, show]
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
    ui: bool,
) -> Option<Value> {
    let outcome = match name {
        LIST_TARGETS => list_targets(backend, arguments),
        SHOW_RESULT => show_result(backend, arguments, ui),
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

fn show_result(
    backend: &dyn Backend,
    arguments: Option<&Map<String, Value>>,
    ui: bool,
) -> Result<Value, ServiceError> {
    let empty = Map::new();
    let args: ShowArgs = serde_json::from_value(Value::Object(arguments.unwrap_or(&empty).clone()))
        .map_err(|e| {
            invalid(format!(
                "show_result needs a resultId and may take a view. {e}"
            ))
        })?;
    let mut result = backend.result(&args.result_id)?;
    match args.view {
        Some(ViewChoice::Table) => result.preferred = ViewChoice::Table,
        Some(ViewChoice::Chart) if result.chart.is_none() => {
            return Err(invalid("This result has no chart. Ask for the table."));
        }
        Some(ViewChoice::Chart) => result.preferred = ViewChoice::Chart,
        None => {}
    }
    let mut out = json!({
        "content": [{ "type": "text", "text": result.summary(ui) }]
    });
    if ui {
        out["structuredContent"] = json!(result.envelope());
        out["_meta"] = json!({ ROWS_META_KEY: result.rows_json() });
    }
    Ok(out)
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
        assert_eq!(TOOL_NAMES, [LIST_TARGETS, SHOW_RESULT]);
        for name in TOOL_NAMES {
            for word in ["approve", "commit", "credential", "grant", "write"] {
                assert!(!name.contains(word), "{name}");
            }
        }
        let names: Vec<String> = definitions(&Demo, true)
            .iter()
            .filter_map(|d| d["name"].as_str().map(str::to_owned))
            .collect();
        assert_eq!(names, TOOL_NAMES);
    }

    #[test]
    fn ui_metadata_only_with_ui() {
        assert!(
            definitions(&Demo, false)
                .iter()
                .all(|d| d.get("_meta").is_none())
        );
        assert!(
            definitions(&Demo, true)
                .iter()
                .any(|d| d["_meta"]["ui"]["resourceUri"] == view::URI)
        );
    }

    #[test]
    fn offline_every_tool_is_app_not_running() {
        for (name, a) in [
            (LIST_TARGETS, json!({})),
            (SHOW_RESULT, json!({ "resultId": "x" })),
        ] {
            let out = call(&Offline, name, Some(&args(a)), true).expect("known tool");
            assert_eq!(out["isError"], true);
            assert_eq!(out["structuredContent"]["error"]["code"], "APP_NOT_RUNNING");
        }
    }

    #[test]
    fn unknown_tool_is_none() {
        assert!(call(&Demo, "approve_change", None, true).is_none());
    }

    #[test]
    fn rows_stay_out_of_model_visible_fields() {
        let out = call(
            &Demo,
            SHOW_RESULT,
            Some(&args(json!({ "resultId": "sample_accounts" }))),
            true,
        )
        .expect("known");
        let visible = json!([out["content"], out["structuredContent"]]).to_string();
        assert!(!visible.contains("SENTINEL"));
        assert!(out["_meta"][ROWS_META_KEY].is_array());
    }

    #[test]
    fn no_ui_means_no_structured_content_or_rows() {
        let out = call(
            &Demo,
            SHOW_RESULT,
            Some(&args(json!({ "resultId": "sample_accounts" }))),
            false,
        )
        .expect("known");
        assert!(out.get("structuredContent").is_none());
        assert!(out.get("_meta").is_none());
    }

    #[test]
    fn bad_input_is_a_tool_error() {
        for a in [
            json!({}),
            json!({ "resultId": 3 }),
            json!({ "resultId": "sample_accounts", "x": 1 }),
            json!({ "resultId": "nope" }),
        ] {
            let out = call(&Demo, SHOW_RESULT, Some(&args(a)), true).expect("known");
            assert_eq!(out["isError"], true);
        }
    }
}
