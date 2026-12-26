//! The bundled MCP App, and what travels between it and this server.
//!
//! A host keeps the whole answer to an agent's call and gives a part of it to the model. So that
//! answer carries no rows, only a ticket in `_meta`. The view calls [`READ_VIEW`] with it. The
//! host gives what comes back to the view alone, and the page still goes in `_meta`, where no
//! model reads it even if a host lets one make the call.

use mirno_contracts::{ErrorCode, ServiceError, ToolDefinition, ViewPage, ViewRequest, ViewTicket};
use serde_json::{Map, Value, json};

/// Built from `packages/mcp-view` and committed, so `cargo build` needs no Node.
/// `pnpm --filter @mirno/mcp-view check:fresh` fails when this file is out of date.
pub const HTML: &str = include_str!("../assets/result.html");

pub const URI: &str = "ui://mirno/result.html";
pub const MIME_TYPE: &str = "text/html;profile=mcp-app";

/// The tool a host shows the view for.
pub const SHOW_RESULT: &str = "show_result";
/// Both an agent and a person who uses the view may ask for this.
const OPEN_WORKSPACE: &str = "open_workspace";
/// The tool only the view calls.
pub const READ_VIEW: &str = "read_view";

/// `_meta` key of the ticket in the answer of [`SHOW_RESULT`].
pub const TICKET_META_KEY: &str = "mirno/ticket";
/// `_meta` key of the page in the answer of [`READ_VIEW`].
pub const PAGE_META_KEY: &str = "mirno/page";

/// Resource metadata. The view loads nothing from anywhere, so it declares no domains at all.
#[must_use]
pub fn resource_meta() -> Value {
    json!({
        "ui": {
            "csp": {
                "connectDomains": [],
                "resourceDomains": [],
                "frameDomains": [],
                "baseUriDomains": []
            },
            "prefersBorder": false
        }
    })
}

/// A tool as `tools/list` tells it. Every source builds its list here, so the hints that tell a
/// host what it may run unasked come from the definition and from nowhere else.
fn tool_json(tool: &ToolDefinition) -> Value {
    json!({
        "name": tool.name,
        "description": tool.description,
        "inputSchema": tool.input_schema,
        "annotations": {
            "readOnlyHint": tool.read_only,
            "destructiveHint": false,
            "openWorldHint": false
        }
    })
}

/// The tools for `tools/list`. With a view, it says which tools show the view and which ones the
/// view may call, and adds its own tool.
#[must_use]
pub fn tool_list(tools: &[ToolDefinition], with_view: bool) -> Vec<Value> {
    let mut tools: Vec<Value> = tools
        .iter()
        // A host that shows the view is a paired program, with no conversation in Mirno.
        .filter(|tool| !(with_view && tool.conversation_only))
        .map(tool_json)
        .collect();
    if with_view {
        add_view(&mut tools);
    }
    tools
}

fn add_view(tools: &mut Vec<Value>) {
    for tool in tools.iter_mut() {
        tool["_meta"] = match tool["name"].as_str() {
            Some(SHOW_RESULT) => json!({
                "ui": { "resourceUri": URI, "visibility": ["model"] },
                // The name from before the extension was final. Some hosts still read it.
                "ui/resourceUri": URI
            }),
            Some(OPEN_WORKSPACE) => json!({ "ui": { "visibility": ["model", "app"] } }),
            _ => json!({ "ui": { "visibility": ["model"] } }),
        };
    }
    tools.push(json!({
        "name": READ_VIEW,
        "title": "Read the view",
        "description": "For the Mirno view only. It needs a ticket that only the view has, and returns nothing to you.",
        "inputSchema": schemars::schema_for!(ViewRequest).to_value(),
        "annotations": { "readOnlyHint": true, "destructiveHint": false, "openWorldHint": false },
        "_meta": { "ui": { "visibility": ["app"] } }
    }));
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

/// What the view sent.
///
/// # Errors
/// Returns a sentence when it is not a request of a view.
pub fn request(arguments: Option<&Map<String, Value>>) -> Result<ViewRequest, ServiceError> {
    let arguments = Value::Object(arguments.cloned().unwrap_or_default());
    serde_json::from_value(arguments).map_err(|error| {
        ServiceError::new(
            ErrorCode::InvalidRequest,
            format!("{READ_VIEW} needs the ticket of a view. {error}"),
        )
    })
}

/// The answer to an agent's call. Hosts hand `structuredContent` to the model as well, so there
/// is none.
#[must_use]
pub fn answer(text: &str, ticket: Option<&ViewTicket>) -> Value {
    let mut out = json!({ "content": [{ "type": "text", "text": text }] });
    if let Some(ticket) = ticket {
        out["_meta"] = json!({ TICKET_META_KEY: ticket });
    }
    out
}

/// The answer to the view.
#[must_use]
pub fn page(page: &ViewPage) -> Value {
    json!({
        "content": [{ "type": "text", "text": "The page is in the Mirno view." }],
        "_meta": { PAGE_META_KEY: page }
    })
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;
    use mirno_contracts::tool_definitions;

    #[test]
    fn csp_declares_no_domains() {
        let meta = resource_meta();
        for key in [
            "connectDomains",
            "resourceDomains",
            "frameDomains",
            "baseUriDomains",
        ] {
            assert_eq!(meta["ui"]["csp"][key], json!([]));
        }
    }

    #[test]
    fn bundle_is_self_contained() {
        assert!(HTML.to_ascii_lowercase().starts_with("<!doctype html>"));
        assert!(!HTML.contains("src=\"http"));
        assert!(!HTML.contains("href=\"http"));
    }

    #[test]
    fn a_view_can_call_only_its_own_tool_and_open_mirno() {
        let tools = tool_list(tool_definitions(), true);
        let with = |who: &str| -> Vec<&str> {
            tools
                .iter()
                .filter(|tool| {
                    let visibility = tool["_meta"]["ui"]["visibility"].as_array().unwrap();
                    visibility.iter().any(|one| one == who)
                })
                .map(|tool| tool["name"].as_str().unwrap())
                .collect()
        };
        assert_eq!(with("app"), [OPEN_WORKSPACE, READ_VIEW]);
        let model: Vec<&str> = tool_definitions()
            .iter()
            .filter(|tool| !tool.conversation_only)
            .map(|tool| tool.name.as_str())
            .collect();
        assert_eq!(with("model"), model);
        assert!(!model.contains(&"suggest_area_names"));
        let shows: Vec<&Value> = tools
            .iter()
            .filter(|tool| tool["_meta"]["ui"]["resourceUri"] == URI)
            .collect();
        assert_eq!(shows.len(), 1);
        assert_eq!(shows[0]["name"], SHOW_RESULT);
    }

    #[test]
    fn a_view_shows_a_ticket_and_nothing_else() {
        let object = |value: Value| value.as_object().cloned().unwrap();
        let read = request(Some(&object(json!({ "ticket": "vtk_1" })))).unwrap();
        assert_eq!((read.ticket.as_str(), read.page), ("vtk_1", 0));
        for wrong in [
            json!({}),
            json!({ "ticket": "vtk_1", "page": -1 }),
            json!({ "ticket": "vtk_1", "resultId": "res_1" }),
        ] {
            let error = request(Some(&object(wrong))).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest);
        }
    }
}
