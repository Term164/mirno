#![allow(clippy::unwrap_used, clippy::expect_used)]
use mirno_contracts::*;

#[test]
fn defaults_file_is_valid() {
    let d = defaults();
    assert_eq!(d.product.name, "Mirno");
    assert_eq!(d.limits.agent.max_rows, 1000);
    assert!(d.limits.shutdown.work_ms < d.limits.shutdown.total_ms);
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
        "passphrase",
        "keychain",
    ] {
        assert!(
            !names.iter().any(|name| name.contains(forbidden)),
            "{forbidden} is callable"
        );
    }
}

/// The kinds a tagged enum has, in order.
fn kinds<T: schemars::JsonSchema>() -> Vec<String> {
    let schema = serde_json::to_value(schemars::schema_for!(T)).unwrap();
    let mut kinds: Vec<String> = schema["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .map(|variant| {
            let tag = variant["properties"]
                .as_object()
                .unwrap()
                .values()
                .find_map(|field| field["const"].as_str());
            tag.unwrap().to_owned()
        })
        .collect();
    kinds.sort();
    kinds
}

/// Words cannot say what a request does, so the lists are written out. Before adding a name here,
/// make sure that it does not let the page or an agent widen access, approve or change data.
#[test]
fn nothing_new_can_be_called_without_being_named_here() {
    let named = |names: &str| {
        let mut names: Vec<String> = names.split_whitespace().map(str::to_owned).collect();
        names.sort();
        names
    };
    assert_eq!(kinds::<ToolCall>(), named(TOOL_CALLS));
    assert_eq!(kinds::<Request>(), named(REQUESTS));
    assert_eq!(kinds::<ReviewRequest>(), named(REVIEW_REQUESTS));
}

const SECRET_WORDS: [&str; 5] = ["password", "secret", "passphrase", "credential", "keychain"];

/// Every property in a schema, with the schema that describes it.
fn properties(schema: &serde_json::Value, out: &mut Vec<(String, serde_json::Value)>) {
    match schema {
        serde_json::Value::Object(map) => {
            for (key, value) in map {
                if let ("properties", serde_json::Value::Object(fields)) = (key.as_str(), value) {
                    out.extend(
                        fields
                            .iter()
                            .map(|(name, field)| (name.clone(), field.clone())),
                    );
                }
                properties(value, out);
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|item| properties(item, out)),
        _ => {}
    }
}

fn mentions_secret(name: &str) -> bool {
    let name = name.to_lowercase();
    SECRET_WORDS.iter().any(|word| name.contains(word))
}

fn secret_properties<T: schemars::JsonSchema>() -> Vec<(String, serde_json::Value)> {
    let mut all = Vec::new();
    properties(
        &serde_json::to_value(schemars::schema_for!(T)).unwrap(),
        &mut all,
    );
    all.into_iter()
        .filter(|(name, _)| mentions_secret(name))
        .collect()
}

/// A response may say that a secret is held, as the `SecretState` enum, and nothing else.
fn assert_only_secret_states<T: schemars::JsonSchema>(what: &str) {
    for (name, schema) in secret_properties::<T>() {
        let target = schema.to_string();
        assert!(
            target.contains("/SecretState\"") || target.contains("/SecretStates\""),
            "{what} carries {name}, which is not a SecretState: {target}"
        );
    }
}

#[test]
fn no_response_or_event_can_carry_a_secret() {
    assert_only_secret_states::<Response>("Response");
    assert_only_secret_states::<ResponseEnvelope>("ResponseEnvelope");
    assert_only_secret_states::<ServiceEvent>("ServiceEvent");
    assert_only_secret_states::<ToolOutput>("ToolOutput");
    assert_only_secret_states::<SetupResponse>("SetupResponse");
    assert_only_secret_states::<SetupResponseEnvelope>("SetupResponseEnvelope");
    assert_only_secret_states::<ReviewResponseEnvelope>("ReviewResponseEnvelope");
    // The check is not vacuous: the setup request really does carry every secret.
    let names: Vec<String> = secret_properties::<SetupRequest>()
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    for secret in ["password", "changePassword", "sshPassphrase"] {
        assert!(names.iter().any(|name| name == secret), "{secret}");
    }
    // And the states the setup response does carry are the ones the check accepts.
    assert!(
        secret_properties::<SetupResponse>()
            .iter()
            .any(|(name, _)| name == "password")
    );
}

#[test]
fn only_setup_requests_can_carry_a_secret() {
    assert!(secret_properties::<Request>().is_empty());
    assert!(secret_properties::<RequestEnvelope>().is_empty());
    assert!(secret_properties::<ToolCall>().is_empty());
    assert!(secret_properties::<ReviewRequestEnvelope>().is_empty());
    assert!(!secret_properties::<SetupRequestEnvelope>().is_empty());
}

#[test]
fn setup_and_ordinary_requests_do_not_overlap() {
    let (mut setup, mut ordinary) = (Vec::new(), Vec::new());
    callable_names(
        &serde_json::to_value(schemars::schema_for!(SetupRequest)).unwrap(),
        &mut setup,
    );
    callable_names(
        &serde_json::to_value(schemars::schema_for!(Request)).unwrap(),
        &mut ordinary,
    );
    for kind in [
        "loaddraft",
        "checkdraft",
        "savedraft",
        "removeconnection",
        "createproject",
        "renameproject",
        "choosefile",
    ] {
        assert!(
            setup.contains(&kind.to_owned()),
            "{kind} is not a setup request"
        );
        assert!(
            !ordinary.contains(&kind.to_owned()),
            "{kind} is an ordinary request"
        );
    }
    // The ordinary window can only ask for the setup window to open.
    assert!(ordinary.contains(&"opensetup".to_owned()));
}

/// An approval names one preview. The values it approves are never taken from the window.
#[test]
fn the_review_window_can_only_name_what_the_service_holds() {
    let mut fields = Vec::new();
    field_names(schemars::schema_for!(ReviewRequest).as_value(), &mut fields);
    fields.sort();
    fields.dedup();
    assert_eq!(fields, ["connectionId", "kind", "previewId", "proposalId"]);
    let approval = r#"{"kind":"askApproval","proposalId":"p","previewId":"v"}"#;
    assert!(serde_json::from_str::<ReviewRequest>(approval).is_ok());
    assert!(serde_json::from_str::<Request>(approval).is_err());
    assert!(serde_json::from_str::<SetupRequest>(approval).is_err());
    // Only a test names a connection. An approval is for the target of its own preview.
    let elsewhere = r#"{"kind":"askApproval","proposalId":"p","previewId":"v","connectionId":"c"}"#;
    assert!(serde_json::from_str::<ReviewRequest>(elsewhere).is_err());
}

#[test]
fn a_change_is_bounded_by_the_defaults() {
    let c = &defaults().changes;
    assert_eq!(
        (c.preview_seconds, c.rows_max, c.retention_days),
        (300, 100, 7)
    );
    assert!(c.lock_timeout_ms < c.write_timeout_ms);
}

#[test]
fn debug_output_never_shows_a_secret() {
    let request = SetupRequest::CheckDraft {
        draft: ConnectionDraft {
            connection_id: None,
            project_id: None,
            base_revision: None,
            name: "n".into(),
            environment: Environment::Unclassified,
            endpoint: DraftEndpoint::Sqlite { path: "/x".into() },
            agent_reads: AgentReads::Ask,
            restricted_columns: vec![],
            follows_replaced: false,
        },
        secrets: DraftSecrets {
            password: SecretChange::Set {
                value: SecretText::new("SENTINEL-PASSWORD"),
            },
            change_password: SecretChange::Set {
                value: SecretText::new("SENTINEL-CHANGE-PASSWORD"),
            },
            ssh_passphrase: SecretChange::Set {
                value: SecretText::new("SENTINEL-PASSPHRASE"),
            },
        },
    };
    let envelope = SetupRequestEnvelope {
        protocol: PROTOCOL_VERSION,
        request_id: "r".into(),
        request,
    };
    assert!(!format!("{envelope:?}").contains("SENTINEL"));
    assert!(!format!("{:#?}", envelope.request).contains("SENTINEL"));
}

#[test]
fn setup_requests_reject_unknown_properties() {
    let bad = r#"{"kind":"chooseFile","purpose":"caFile","path":"/etc/passwd"}"#;
    assert!(serde_json::from_str::<SetupRequest>(bad).is_err());
    let ordinary = r#"{"kind":"saveDraft"}"#;
    assert!(serde_json::from_str::<Request>(ordinary).is_err());
    let setup = r#"{"kind":"bootstrap"}"#;
    assert!(serde_json::from_str::<SetupRequest>(setup).is_err());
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

/// The messages that cross a process boundary.
fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![
        ("request-envelope", schemars::schema_for!(RequestEnvelope)),
        ("response-envelope", schemars::schema_for!(ResponseEnvelope)),
        ("service-event", schemars::schema_for!(ServiceEvent)),
        ("tool-call", schemars::schema_for!(ToolCall)),
        ("tool-output", schemars::schema_for!(ToolOutput)),
        (
            "setup-request-envelope",
            schemars::schema_for!(SetupRequestEnvelope),
        ),
        (
            "setup-response-envelope",
            schemars::schema_for!(SetupResponseEnvelope),
        ),
        (
            "review-request-envelope",
            schemars::schema_for!(ReviewRequestEnvelope),
        ),
        (
            "review-response-envelope",
            schemars::schema_for!(ReviewResponseEnvelope),
        ),
    ]
}

#[test]
fn export_json_schemas() {
    let dir = std::path::PathBuf::from(
        std::env::var_os("MIRNO_SCHEMA_DIR").expect("set in .cargo/config.toml"),
    );
    std::fs::create_dir_all(&dir).unwrap();
    for (name, schema) in schemas() {
        let text = serde_json::to_string_pretty(&schema).unwrap() + "\n";
        std::fs::write(dir.join(format!("{name}.schema.json")), text).unwrap();
    }
}

/// Collects the field names of every object in a schema.
fn field_names(value: &serde_json::Value, found: &mut Vec<String>) {
    match value {
        serde_json::Value::Object(map) => {
            if let Some(serde_json::Value::Object(fields)) = map.get("properties") {
                found.extend(fields.keys().cloned());
            }
            map.values().for_each(|v| field_names(v, found));
        }
        serde_json::Value::Array(items) => items.iter().for_each(|v| field_names(v, found)),
        _ => {}
    }
}

#[test]
fn every_field_is_camel_case_on_the_wire() {
    for (name, schema) in schemas() {
        let mut fields = Vec::new();
        field_names(schema.as_value(), &mut fields);
        assert!(fields.len() > 1, "{name}: no fields found");
        fields.retain(|f| f.contains('_'));
        assert!(fields.is_empty(), "{name}: {fields:?}");
    }
}

const TOOL_CALLS: &str = "describe_table explain_query list_targets open_workspace propose_change \
    run_read_query search_schema show_relationships show_result suggest_area_names";
/// The review window asks for an approval. None of these gives one.
const REVIEW_REQUESTS: &str = "loadReview preview askApproval testOnDump";
const REQUESTS: &str = "bootstrap connect disconnect setDefaultConnection getCatalog getDefinition getAreaNames nameAreas listThreads \
    createThread getThread updateThread deleteThread listArtifacts getArtifact openArtifact \
    createArtifact updateDraft setChart copyArtifact closeArtifact analyzeSql \
    runArtifact cancelQuery acknowledgeBatch getPage getCellValue saveResult explainArtifact listSavedQueries \
    saveQuery deleteSavedQuery listProviders chooseProgram followRow forgetProgram sendPrompt draftSummary stopTurn resolveAccess \
    listGrants revokeGrant listClients pairClient removeClient listProposals getProposal discardProposal copyProposal testOnDump \
    openReview listReceipts draftChange getEditing draftEdits draftNewRow draftDeletion revertReceipt checkOutcome settleOutcome forgetRecovery openSetup addSample \
    checkForUpdate getProblemReport openHelp";

#[test]
fn a_tool_is_called_by_its_name_on_the_wire() {
    let calls = [
        ToolCall::ListTargets {},
        ToolCall::SearchSchema {
            connection_id: "con".into(),
            query: String::new(),
        },
        ToolCall::DescribeTable {
            connection_id: "con".into(),
            schema: None,
            table: "t".into(),
        },
        ToolCall::ShowRelationships {
            connection_id: "con".into(),
            tables: Vec::new(),
        },
        ToolCall::SuggestAreaNames {
            connection_id: "con".into(),
            names: Vec::new(),
        },
        ToolCall::RunReadQuery {
            connection_id: "con".into(),
            sql: "SELECT 1".into(),
            params: Vec::new(),
            title: String::new(),
            note: None,
        },
        ToolCall::ExplainQuery {
            connection_id: "con".into(),
            sql: "SELECT 1".into(),
            params: Vec::new(),
        },
        ToolCall::ShowResult {
            result_id: "res".into(),
            chart: None,
        },
        ToolCall::OpenWorkspace {
            artifact_id: "art".into(),
        },
        ToolCall::ProposeChange {
            connection_id: "con".into(),
            title: String::new(),
            intent: String::new(),
            sql: String::new(),
        },
    ];
    for call in calls {
        let wire = serde_json::to_value(&call).unwrap();
        assert_eq!(wire["tool"], call.name());
    }
}

#[test]
fn paired_programs_leave_places_for_agents() {
    let (link, pairing) = (&defaults().link, &defaults().pairing);
    assert!(pairing.sessions_per_client_max < pairing.sessions_max);
    assert!(pairing.sessions_max < link.connections_max);
    assert!(link.calls_per_connection_max < link.calls_waiting_max);
    assert!(pairing.result_store_bytes < defaults().limits.result_store_bytes);
}

/// Hosts may run a tool unasked when it says that it only reads.
#[test]
fn only_tools_that_leave_nothing_behind_are_called_read_only() {
    let reads: Vec<_> = mirno_contracts::tool_definitions()
        .iter()
        .filter(|tool| tool.read_only)
        .map(|tool| tool.name.as_str())
        .collect();
    assert_eq!(
        reads,
        [
            "list_targets",
            "search_schema",
            "describe_table",
            "show_relationships",
            "suggest_area_names",
            "run_read_query",
            "explain_query"
        ]
    );
}

#[test]
fn a_new_summary_and_the_latest_one_leave_room_for_what_was_said() {
    let limits = &mirno_contracts::defaults().limits;
    assert!(limits.agent_summary_max_chars * 2 < limits.agent_history_max_chars);
}
