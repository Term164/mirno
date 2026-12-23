//! The tools as an agent host is told about them, made from [`ToolCall`] itself. A provider and the
//! MCP server therefore describe exactly what the service accepts.

use crate::ToolCall;
use serde_json::{Map, Value};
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
}

/// Tools that save something or change what the person has in front.
const NOT_READ_ONLY: [&str; 3] = ["show_result", "open_workspace", "propose_change"];

/// Every tool, in the order of [`ToolCall`].
#[must_use]
pub fn tool_definitions() -> &'static [ToolDefinition] {
    static TOOLS: LazyLock<Vec<ToolDefinition>> = LazyLock::new(build);
    &TOOLS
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
    Some(ToolDefinition {
        name: name.to_owned(),
        read_only: !NOT_READ_ONLY.contains(&name),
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
