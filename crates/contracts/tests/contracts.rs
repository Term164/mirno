#![allow(clippy::unwrap_used, clippy::expect_used)]
use mirno_contracts::*;

#[test]
fn defaults_file_is_valid() {
    let d = defaults();
    assert_eq!(d.product.name, "Mirno");
    assert_eq!(d.limits.agent.max_rows, 1000);
    assert_eq!(d.changes.max_rows, 100);
}

#[test]
fn layout_ranges_hold_their_defaults() {
    let l = &defaults().layout;
    assert!((l.rail_min_px..=l.rail_max_px).contains(&l.rail_px));
    assert!((l.agent_min_px..=l.agent_max_px).contains(&l.agent_px));
    assert!(l.editor_split_min < l.editor_split && l.editor_split < l.editor_split_max);
    assert!(l.editor_split_max < 1.0 && l.editor_split_min > 0.0);
}

#[test]
fn large_integers_survive_json() {
    let cell = Cell::int(i64::MAX);
    let json = serde_json::to_string(&cell).unwrap();
    assert_eq!(json, r#"{"t":"int","v":"9223372036854775807"}"#);
    assert_eq!(serde_json::from_str::<Cell>(&json).unwrap(), cell);
}

#[test]
fn unknown_properties_are_rejected() {
    let bad = r#"{"chart":"bar","xColumnId":"c0","yColumnId":"c1","title":"t","measure":"m","script":"alert(1)"}"#;
    assert!(serde_json::from_str::<ChartSpec>(bad).is_err());
    let bad = r#"{"kind":"cancelQuery","queryId":"q","actor":{"kind":"person"}}"#;
    assert!(serde_json::from_str::<Request>(bad).is_err());
}

/// Collects every name a caller could send, ignoring documentation text.
fn callable_names(schema: &serde_json::Value, out: &mut Vec<String>) {
    match schema {
        serde_json::Value::Object(map) => {
            for (key, value) in map {
                match (key.as_str(), value) {
                    ("description" | "title", serde_json::Value::String(_)) => {}
                    ("const", serde_json::Value::String(name)) => out.push(name.to_lowercase()),
                    ("properties", serde_json::Value::Object(fields)) => {
                        out.extend(fields.keys().map(|name| name.to_lowercase()));
                        fields.values().for_each(|field| callable_names(field, out));
                    }
                    _ => callable_names(value, out),
                }
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|item| callable_names(item, out)),
        _ => {}
    }
}

#[test]
fn no_tool_or_request_can_approve() {
    let mut names = Vec::new();
    callable_names(
        &serde_json::to_value(schemars::schema_for!(ToolCall)).unwrap(),
        &mut names,
    );
    callable_names(
        &serde_json::to_value(schemars::schema_for!(Request)).unwrap(),
        &mut names,
    );
    assert!(
        names.contains(&"propose_change".to_owned()) && names.contains(&"runartifact".to_owned())
    );
    for forbidden in [
        "approve",
        "commit",
        "credential",
        "password",
        "secret",
        "creategrant",
        "elevate",
    ] {
        assert!(
            !names.iter().any(|name| name.contains(forbidden)),
            "{forbidden} is callable"
        );
    }
}

#[test]
fn incompatible_protocol_is_refused() {
    let envelope = RequestEnvelope {
        protocol: 99,
        request_id: "r".into(),
        request: Request::Bootstrap,
    };
    assert_eq!(
        envelope.check_protocol().unwrap_err().code,
        ErrorCode::UnsupportedProtocol
    );
}

/// Writes JSON Schemas for the messages that cross a process boundary.
#[test]
fn export_json_schemas() {
    let dir =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packages/contracts/schemas");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, schema) in [
        ("request-envelope", schemars::schema_for!(RequestEnvelope)),
        ("response-envelope", schemars::schema_for!(ResponseEnvelope)),
        ("service-event", schemars::schema_for!(ServiceEvent)),
        ("tool-call", schemars::schema_for!(ToolCall)),
        ("tool-output", schemars::schema_for!(ToolOutput)),
    ] {
        let text = serde_json::to_string_pretty(&schema).unwrap() + "\n";
        std::fs::write(dir.join(format!("{name}.schema.json")), text).unwrap();
    }
}
