//! The tools as an agent host is told about them, made from [`ToolCall`] itself. A provider and the
//! MCP server therefore describe exactly what the service accepts.

use crate::{ArtifactId, ConnectionId, ErrorCode, ResultId, ServiceError, ToolCall};
use serde_json::{Map, Value, json};
use std::{collections::BTreeSet, sync::LazyLock};

const DEFINITIONS: &str = "$defs";

#[derive(Debug, Clone, PartialEq)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    /// JSON Schema of the arguments, complete in itself.
    pub input_schema: Value,
    /// It leaves nothing behind that a person did not ask for. Hosts may run such a tool unasked.
    pub read_only: bool,
    /// It only means something in a conversation in Mirno.
    pub conversation_only: bool,
}

/// One call of each tool, to ask [`ToolCall::is_read_only`] by name. A test keeps it complete.
fn one_of_each() -> Vec<ToolCall> {
    let connection_id = ConnectionId::from("con_0");
    let sql = String::new();
    vec![
        ToolCall::ListTargets {},
        ToolCall::SearchSchema {
            connection_id: connection_id.clone(),
            query: String::new(),
        },
        ToolCall::DescribeTable {
            connection_id: connection_id.clone(),
            schema: None,
            table: String::new(),
        },
        ToolCall::ShowRelationships {
            connection_id: connection_id.clone(),
            tables: Vec::new(),
        },
        ToolCall::SuggestAreaNames {
            connection_id: connection_id.clone(),
            names: Vec::new(),
        },
        ToolCall::RunReadQuery {
            connection_id: connection_id.clone(),
            sql: sql.clone(),
            params: Vec::new(),
            title: String::new(),
            note: None,
        },
        ToolCall::ExplainQuery {
            connection_id: connection_id.clone(),
            sql: sql.clone(),
            params: Vec::new(),
        },
        ToolCall::ShowResult {
            result_id: ResultId::from("res_0"),
            chart: None,
        },
        ToolCall::OpenWorkspace {
            artifact_id: ArtifactId::from("art_0"),
        },
        ToolCall::ProposeChange {
            connection_id,
            title: String::new(),
            intent: String::new(),
            sql,
        },
    ]
}

/// Every tool, in the order of [`ToolCall`].
#[must_use]
pub fn tool_definitions() -> &'static [ToolDefinition] {
    static TOOLS: LazyLock<Vec<ToolDefinition>> = LazyLock::new(build);
    &TOOLS
}

impl ToolCall {
    /// The call as the service takes it, from what an agent sent.
    ///
    /// # Errors
    /// Returns a sentence for the agent that names the argument that is wrong.
    pub fn from_parts(
        name: &str,
        arguments: Option<&Map<String, Value>>,
    ) -> Result<Self, ServiceError> {
        let invalid = |message| ServiceError::new(ErrorCode::InvalidRequest, message);
        if !tool_definitions().iter().any(|tool| tool.name == name) {
            return Err(invalid(format!("There is no tool with the name {name}.")));
        }
        let arguments = arguments.cloned().unwrap_or_default();
        serde_json::from_value(json!({ "tool": name, "arguments": arguments }))
            .map_err(|error| invalid(format!("The arguments of {name} are not right: {error}.")))
    }
}

fn build() -> Vec<ToolDefinition> {
    let root = schemars::schema_for!(ToolCall).to_value();
    let shared = root[DEFINITIONS].as_object().cloned().unwrap_or_default();
    root["oneOf"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|variant| definition(variant, &shared))
        .collect()
}

fn definition(variant: &Value, shared: &Map<String, Value>) -> Option<ToolDefinition> {
    let mut input_schema = variant["properties"]["arguments"].clone();
    let used = used_definitions(&input_schema, shared);
    let object = input_schema.as_object_mut()?;
    object
        .entry("properties")
        .or_insert_with(|| Value::Object(Map::new()));
    if !used.is_empty() {
        object.insert(DEFINITIONS.to_owned(), Value::Object(used));
    }
    let name = variant["properties"]["tool"]["const"].as_str()?;
    // A tool that is not in the list is not read-only.
    let calls = one_of_each();
    let call = calls.iter().find(|call| call.name() == name);
    Some(ToolDefinition {
        name: name.to_owned(),
        read_only: call.is_some_and(ToolCall::is_read_only),
        conversation_only: call.is_some_and(ToolCall::is_conversation_only),
        description: variant["description"].as_str()?.to_owned(),
        input_schema,
    })
}

/// The shared types a schema needs, also those its types need.
fn used_definitions(schema: &Value, shared: &Map<String, Value>) -> Map<String, Value> {
    let mut names = BTreeSet::new();
    let mut open = vec![schema];
    while let Some(value) = open.pop() {
        match value {
            Value::Object(map) => {
                let name = map
                    .get("$ref")
                    .and_then(Value::as_str)
                    .and_then(|reference| reference.rsplit('/').next());
                if let Some((name, target)) = name.and_then(|name| shared.get_key_value(name))
                    && names.insert(name.clone())
                {
                    open.push(target);
                }
                open.extend(map.values());
            }
            Value::Array(items) => open.extend(items),
            _ => {}
        }
    }
    names
        .into_iter()
        .filter_map(|name| {
            shared
                .get(&name)
                .map(|target| (name.clone(), target.clone()))
        })
        .collect()
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_is_described_and_none_is_privileged() {
        let names: Vec<&str> = tool_definitions().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "list_targets",
                "search_schema",
                "describe_table",
                "show_relationships",
                "suggest_area_names",
                "run_read_query",
                "explain_query",
                "show_result",
                "open_workspace",
                "propose_change"
            ]
        );
        for tool in tool_definitions() {
            for word in ["approve", "commit", "credential", "grant", "write"] {
                assert!(!tool.name.contains(word), "{}", tool.name);
            }
            assert!(tool.description.ends_with('.'), "{}", tool.name);
        }
    }

    #[test]
    fn every_tool_has_a_call_to_ask_about() {
        let asked: Vec<&str> = one_of_each().iter().map(ToolCall::name).collect();
        let described: Vec<&str> = tool_definitions().iter().map(|t| t.name.as_str()).collect();
        assert_eq!(asked, described);
    }

    #[test]
    fn a_call_is_checked_when_it_is_made() {
        assert_eq!(
            ToolCall::from_parts("list_targets", None).unwrap(),
            ToolCall::ListTargets {}
        );
        let extra = json!({ "force": true });
        for (name, arguments) in [
            ("list_targets", extra.as_object()),
            ("run_read_query", None),
            ("approve_change", None),
        ] {
            let error = ToolCall::from_parts(name, arguments).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest);
            assert!(error.message.contains(name), "{}", error.message);
        }
    }

    #[test]
    fn every_schema_stands_alone() {
        for tool in tool_definitions() {
            let schema = &tool.input_schema;
            assert_eq!(schema["type"], "object", "{}", tool.name);
            assert_eq!(schema["additionalProperties"], false, "{}", tool.name);
            let text = schema.to_string();
            for (at, _) in text.match_indices("#/$defs/") {
                let name: String = text[at + "#/$defs/".len()..]
                    .chars()
                    .take_while(|c| *c != '"')
                    .collect();
                assert!(
                    schema[DEFINITIONS].get(&name).is_some(),
                    "{}: {name}",
                    tool.name
                );
            }
        }
    }
}
