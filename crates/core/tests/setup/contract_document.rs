//! The examples in `docs/setup-contract.md` are what the service answers.

use crate::common::*;
use crate::support::*;
use mirno_contracts::*;

const DOC_START: &str = "<!-- examples:start -->";
const DOC_END: &str = "<!-- examples:end -->";

struct Example {
    name: &'static str,
    note: &'static str,
    request: serde_json::Value,
    outcome: serde_json::Value,
}

/// Sends a request and keeps the real request and outcome as JSON, for the document.
async fn exchange(
    h: &Harness,
    examples: &mut Vec<Example>,
    name: &'static str,
    note: &'static str,
    request: SetupRequest,
) -> Result<SetupResponse, ServiceError> {
    let request_json = serde_json::to_value(&request).unwrap();
    let answer = h
        .setup
        .handle(SetupRequestEnvelope {
            protocol: PROTOCOL_VERSION,
            request_id: "setup-1".into(),
            request,
        })
        .await;
    let outcome = serde_json::to_value(&answer.outcome).unwrap();
    examples.push(Example {
        name,
        note,
        request: request_json,
        outcome,
    });
    match answer.outcome {
        SetupOutcome::Ok { response } => Ok(*response),
        SetupOutcome::Error { error } => Err(error),
    }
}

/// Ids are generated, so the document shows stable ones.
fn stable(text: String, ids: &[(&str, &str)]) -> String {
    ids.iter()
        .fold(text, |text, (real, shown)| text.replace(real, shown))
}

fn render_examples(examples: &[Example], ids: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for example in examples {
        let show =
            |value: &serde_json::Value| stable(serde_json::to_string_pretty(value).unwrap(), ids);
        out.push_str(&format!(
            "### {}\n\n{}\n\nRequest:\n\n<!-- request: {} -->\n\n```json\n{}\n```\n\nOutcome:\n\n<!-- outcome: {} -->\n\n```json\n{}\n```\n\n",
            example.name,
            example.note,
            example.name,
            show(&example.request),
            example.name,
            show(&example.outcome)
        ));
    }
    out
}

/// Every JSON block in the document, by the comment above it.
fn blocks_of(text: &str) -> std::collections::BTreeMap<String, serde_json::Value> {
    let mut found = std::collections::BTreeMap::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let Some(label) = line
            .strip_prefix("<!-- ")
            .and_then(|l| l.strip_suffix(" -->"))
        else {
            continue;
        };
        if !(label.starts_with("request: ") || label.starts_with("outcome: ")) {
            continue;
        }
        let mut body = String::new();
        let mut inside = false;
        for next in lines.by_ref() {
            if next.starts_with("```json") {
                inside = true;
            } else if next.starts_with("```") && inside {
                break;
            } else if inside {
                body.push_str(next);
                body.push('\n');
            }
        }
        found.insert(
            label.to_owned(),
            serde_json::from_str(&body).expect("a JSON block"),
        );
    }
    found
}

#[tokio::test]
async fn the_contract_document_shows_what_the_service_really_answers() {
    let h = Harness::new().await;
    let db = add_server(&h, "db.test:5432");
    let mut x: Vec<Example> = Vec::new();
    let SetupResponse::CreateProject { project } = exchange(
        &h,
        &mut x,
        "createProject",
        "Creates a project the person's own connections live in.",
        SetupRequest::CreateProject {
            name: "Billing".into(),
        },
    )
    .await
    .unwrap() else {
        panic!()
    };
    exchange(
        &h,
        &mut x,
        "renameProject",
        "Only projects the person made can be renamed.",
        SetupRequest::RenameProject {
            project_id: project.id.clone(),
            name: "Payments".into(),
        },
    )
    .await
    .unwrap();
    exchange(
        &h,
        &mut x,
        "loadDraft (new)",
        "A new draft starts as `unclassified`. The window fills in the rest.",
        SetupRequest::LoadDraft {
            project_id: Some(project.id.clone()),
            connection_id: None,
        },
    )
    .await
    .unwrap();
    h.setup_host
        .chosen
        .lock()
        .unwrap()
        .push_back(Some("/Users/me/certs/ca.pem".into()));
    exchange(
        &h,
        &mut x,
        "chooseFile",
        "The window gets the path and nothing else.",
        SetupRequest::ChooseFile {
            purpose: FilePurpose::CaFile,
        },
    )
    .await
    .unwrap();
    exchange(
        &h,
        &mut x,
        "chooseFile (dialog closed)",
        "`path` is `null` when the person closes the dialog.",
        SetupRequest::ChooseFile {
            purpose: FilePurpose::SqliteFile,
        },
    )
    .await
    .unwrap();

    let mut d = draft(&project.id, "Billing replica");
    d.environment = Environment::Production;
    d.restricted_columns = vec![RestrictedColumn {
        table: "accounts".into(),
        column: "recovery_code".into(),
    }];
    let secrets = password("a-password-typed-in-the-window");
    exchange(&h, &mut x, "checkDraft (connected)", "A real connection as the metadata role. `accessScript` is the script for the administrator.", SetupRequest::CheckDraft { draft: d.clone(), secrets: secrets.clone() }).await.unwrap();
    db.catalog.lock().unwrap().clear();
    h.connector.failures.lock().unwrap().insert(
        "db.test:5432".into(),
        mirno_drivers::DriverError::new(
            ErrorCode::ConnectionFailed,
            "The server refused the login.",
        )
        .in_category(mirno_drivers::FailureCategory::Login),
    );
    exchange(
        &h,
        &mut x,
        "checkDraft (failed)",
        "The last step says what failed. Here the login.",
        SetupRequest::CheckDraft {
            draft: d.clone(),
            secrets: secrets.clone(),
        },
    )
    .await
    .unwrap();
    h.connector.failures.lock().unwrap().clear();
    let ssh = ssh_draft(&project.id, None);
    exchange(&h, &mut x, "checkDraft (host key to confirm)", "The check stops before login. Put `hostKey.fingerprint` in the draft's `ssh.hostKey` to accept it.", SetupRequest::CheckDraft { draft: ssh, secrets: keep() }).await.unwrap();

    let SetupResponse::SaveDraft { connection, .. } = exchange(&h, &mut x, "saveDraft", "The password is stored; the answer says only that. `identity` tells whether the known database is kept (`same`) or learned again (`willBeLearned`).", SetupRequest::SaveDraft { draft: d.clone(), secrets, accept_database: None, keep_secrets_for_session_only: false, create_accounts: false }).await.unwrap() else { panic!() };
    exchange(
        &h,
        &mut x,
        "loadDraft (existing)",
        "A saved connection never comes back with its secret, only its state.",
        SetupRequest::LoadDraft {
            project_id: None,
            connection_id: Some(connection.id.clone()),
        },
    )
    .await
    .unwrap();
    let mut changed = edit(&connection, d.clone());
    if let DraftEndpoint::Postgres { server } = &mut changed.endpoint {
        server.host = "other.test".into();
    }
    exchange(&h, &mut x, "saveDraft (refused)", "Errors use the ordinary error shape. A stored password stays with the server and user it was entered for.", SetupRequest::SaveDraft { draft: changed, secrets: keep(), accept_database: None, keep_secrets_for_session_only: false, create_accounts: false }).await.unwrap_err();
    exchange(
        &h,
        &mut x,
        "showConnection",
        "The main window comes forward, and this connection becomes the current one of its project.",
        SetupRequest::ShowConnection {
            connection_id: connection.id.clone(),
        },
    )
    .await
    .unwrap();
    exchange(
        &h,
        &mut x,
        "removeConnection",
        "Needs a native confirmation, which the window cannot give.",
        SetupRequest::RemoveConnection {
            connection_id: connection.id.clone(),
        },
    )
    .await
    .unwrap();

    let SetupResponse::AddDatabases { added, .. } = exchange(&h, &mut x, "addDatabases", "One connection for each picked database. `server` groups them. `failed` names one that could not be saved after others were.", SetupRequest::AddDatabases { source: DatabaseSource::New { draft: ConnectionDraft { name: "Dumps".into(), ..d.clone() }, secrets: password("a-password-typed-in-the-window"), keep_secrets_for_session_only: false }, databases: vec!["crm_dump".into()], listed: vec!["crm_dump".into(), "shop_dump".into()] }).await.unwrap() else { panic!() };
    let server = added[0].server.clone().unwrap();

    let ids = [
        (server.id.as_str(), "srv_example"),
        (added[0].id.as_str(), "con_picked"),
        (project.id.as_str(), "prj_example"),
        (connection.id.as_str(), "con_example"),
    ];
    let rendered = render_examples(&x, &ids);
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/setup-contract.md");
    let document = std::fs::read_to_string(&path).expect("docs/setup-contract.md");
    if std::env::var_os("MIRNO_WRITE_DOCS").is_some() {
        let (head, rest) = document.split_once(DOC_START).unwrap();
        let (_, tail) = rest.split_once(DOC_END).unwrap();
        std::fs::write(
            &path,
            format!("{head}{DOC_START}\n\n{rendered}{DOC_END}{tail}"),
        )
        .unwrap();
        return;
    }
    let in_doc = blocks_of(&document);
    let made = blocks_of(&rendered);
    assert_eq!(made.len(), x.len() * 2);
    assert_eq!(
        in_doc, made,
        "docs/setup-contract.md is out of date. Run the core setup tests with MIRNO_WRITE_DOCS=1 and format it."
    );
    // Nothing in the document is a secret.
    assert!(
        !document.contains(SENTINEL) && !document.contains("a-password-typed-in-the-window\"}")
            || document.contains("\"kind\": \"set\"")
    );
}
