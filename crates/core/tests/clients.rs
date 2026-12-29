//! Programs a person paired, through the real link.

#![allow(clippy::unwrap_used, clippy::expect_used, reason = "tests")]

mod common;
use common::*;
use mirno_agents::ToolHost;
use mirno_contracts::*;
use mirno_link::{Client, ConnectError, KeyFile};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{sync::mpsc, task::JoinHandle};

const PATIENCE: Duration = Duration::from_secs(10);

async fn try_pair(h: &Harness, project: &str, name: &str) -> Result<PairedClient, ServiceError> {
    let request = Request::PairClient {
        project_id: project.into(),
        name: name.into(),
    };
    match h.req(request).await? {
        Response::PairClient { client } => Ok(client),
        other => panic!("{other:?}"),
    }
}

async fn pair(h: &Harness, name: &str) -> PairedClient {
    try_pair(h, PROJECT, name).await.unwrap()
}

async fn remove(h: &Harness, client: &PairedClient) -> Result<Response, ServiceError> {
    let client_id = client.id.clone();
    h.req(Request::RemoveClient { client_id }).await
}

async fn clients(h: &Harness) -> Vec<PairedClient> {
    match h.req(Request::ListClients).await.unwrap() {
        Response::ListClients {
            clients,
            unavailable: None,
        } => clients,
        other => panic!("{other:?}"),
    }
}

fn ticket_of(client: &PairedClient) -> PathBuf {
    let start = client.start.as_ref().unwrap();
    assert_eq!(start.arguments[0], "--pairing");
    PathBuf::from(&start.arguments[1])
}

async fn connect(ticket: &Path) -> Result<Arc<Client>, ConnectError> {
    let ticket = KeyFile::read(ticket).unwrap();
    Client::connect(&ticket.socket, ticket.key.expose(), defaults())
        .await
        .map(Arc::new)
}

type Answer = Result<String, ServiceError>;

fn spawn_client_call(client: &Arc<Client>, call: ToolCall) -> JoinHandle<Answer> {
    let client = Arc::clone(client);
    tokio::spawn(async move { client.call(call).await.map(|answer| answer.text) })
}

/// Runs a call that needs a person, and allows it.
async fn allowed(h: &mut Harness, client: &Arc<Client>, call: ToolCall) -> (String, Grant) {
    let call = spawn_client_call(client, call);
    let request = next_access_request(&mut h.rx).await;
    let grant = resolve(h, &request, true).await.unwrap().unwrap();
    (call.await.unwrap().unwrap(), grant)
}

async fn next<T>(
    rx: &mut mpsc::Receiver<ServiceEvent>,
    wanted: impl Fn(ServiceEvent) -> Option<T>,
) -> T {
    let found = async {
        loop {
            if let Some(found) = wanted(rx.recv().await.expect("closed")) {
                return found;
            }
        }
    };
    tokio::time::timeout(PATIENCE, found)
        .await
        .expect("no such event came")
}

/// The word after `label` in an answer.
fn word_after<'a>(text: &'a str, label: &str) -> &'a str {
    let rest = text.split(label).nth(1).expect(label);
    rest.split(['.', ' ']).next().unwrap()
}

async fn outcomes(h: &Harness, kind: &str) -> Vec<String> {
    let events = h.service.audit_events().await.unwrap();
    events
        .into_iter()
        .filter(|event| event.kind == kind)
        .map(|event| event.outcome)
        .collect()
}

#[tokio::test]
async fn pairing_waits_for_a_person_and_keeps_the_key_in_one_private_file() {
    let mut h = Harness::new().await;
    let client = pair(&h, "  T3 Code ").await;
    {
        let asked = h.confirm.pairings.lock().unwrap();
        assert_eq!(asked.len(), 1);
        assert_eq!(asked[0].client_name, "T3 Code");
        assert_eq!(asked[0].project_name, "Test");
    }
    let ticket = ticket_of(&client);
    // Who can open them on Windows is tested where the link is.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&ticket), 0o600);
        assert_eq!(mode(ticket.parent().unwrap()), 0o700);
    }
    let key = KeyFile::read(&ticket).unwrap().key;
    assert!(!format!("{key:?}").contains(key.expose()));

    // Neither the window nor any other file gets it.
    let told = next(&mut h.rx, |event| match event {
        ServiceEvent::Client { client } => Some(client),
        _ => None,
    })
    .await;
    assert_eq!(told, client);
    let shown = serde_json::to_string(&(&told, clients(&h).await)).unwrap();
    assert!(!shown.contains(key.expose()));
    let session = connect(&ticket).await.unwrap();
    allowed(&mut h, &session, run_call(SANDBOX, "select id from events")).await;
    let audit = h.service.audit_events().await.unwrap();
    assert!(!format!("{audit:?}").contains(key.expose()));
    for file in files_below(&h.dir) {
        let bytes = std::fs::read(&file).unwrap_or_default();
        let found = bytes
            .windows(key.expose().len())
            .any(|part| part == key.expose().as_bytes());
        assert_eq!(found, file == ticket, "{}", file.display());
    }
}

fn files_below(folder: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(folder).unwrap().flatten() {
        let kind = entry.file_type().unwrap();
        if kind.is_dir() {
            files.extend(files_below(&entry.path()));
        } else if kind.is_file() {
            files.push(entry.path());
        }
    }
    files
}

#[tokio::test]
async fn nothing_is_paired_without_a_yes() {
    let h = Harness::new().await;
    h.confirm
        .allow_changes
        .store(false, std::sync::atomic::Ordering::SeqCst);
    let error = try_pair(&h, PROJECT, "Editor").await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert!(clients(&h).await.is_empty());
    let folder = h.dir.join("link").join(&defaults().pairing.folder);
    assert_eq!(std::fs::read_dir(folder).unwrap().count(), 0);
}

#[tokio::test]
async fn names_are_checked_before_a_person_is_asked() {
    let h = Harness::new().await;
    pair(&h, "Editor").await;
    let long = "x".repeat(defaults().pairing.name_max_chars + 1);
    for (project, name, code) in [
        (PROJECT, "editor", ErrorCode::NameTaken),
        (PROJECT, "", ErrorCode::InvalidRequest),
        (PROJECT, "Safe\u{202E}", ErrorCode::InvalidRequest),
        (PROJECT, &long, ErrorCode::InvalidRequest),
        ("prj_missing", "Other", ErrorCode::NotFound),
    ] {
        let error = try_pair(&h, project, name).await.unwrap_err();
        assert_eq!(error.code, code, "{name}");
    }
    assert_eq!(h.confirm.pairings.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn only_so_many_programs_can_be_paired() {
    let h = Harness::build(None, |options| options.pairing.clients_max = 1, false).await;
    let first = pair(&h, "One").await;
    let error = try_pair(&h, PROJECT, "Two").await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
    remove(&h, &first).await.unwrap();
    pair(&h, "Two").await;
}

#[tokio::test]
async fn without_a_link_nothing_is_paired_and_the_reason_is_given() {
    let h = Harness::new().await;
    let dir = h.dir.clone();
    // A second Mirno on the same data finds the link taken.
    let other = Harness::build(Some(dir), |_| {}, false).await;
    let Response::ListClients { unavailable, .. } = other.req(Request::ListClients).await.unwrap()
    else {
        panic!()
    };
    let error = try_pair(&other, PROJECT, "Editor").await.unwrap_err();
    assert_eq!(error.code, ErrorCode::CapabilityDisabled);
    assert_eq!(Some(error.message), unavailable);
    assert!(other.confirm.pairings.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_program_sees_one_project_only() {
    let h = Harness::new().await;
    let client = pair(&h, "Editor").await;
    let session = connect(&ticket_of(&client)).await.unwrap();
    let targets = session.call(ToolCall::ListTargets {}).await.unwrap().text;
    assert!(targets.contains(LOCAL) && targets.contains(PROD));
    assert!(!targets.contains(OTHER));
    for call in [
        run_call(OTHER, "select id from events"),
        ToolCall::SearchSchema {
            connection_id: OTHER.into(),
            query: String::new(),
        },
        ToolCall::ProposeChange {
            connection_id: OTHER.into(),
            title: "x".into(),
            intent: "x".into(),
            sql: "delete from events".into(),
        },
    ] {
        let other = session.call(call).await.unwrap_err();
        assert_eq!(other.code, ErrorCode::NotFound);
    }
    let missing = session
        .call(run_call("con_missing", "select id from events"))
        .await
        .unwrap_err();
    let other = session
        .call(run_call(OTHER, "select id from events"))
        .await
        .unwrap_err();
    assert_eq!(other, missing);
    assert!(h.db(OTHER).executed().is_empty());
}

#[tokio::test]
async fn a_program_asks_for_sharing_and_display_even_on_a_local_database() {
    let mut h = Harness::new().await;
    let client = pair(&h, "T3 Code").await;
    let session = connect(&ticket_of(&client)).await.unwrap();
    let call = spawn_client_call(&session, run_call(LOCAL, "select id, name from events"));
    let request = next_access_request(&mut h.rx).await;
    for action in [
        GrantAction::ReadMetadata,
        GrantAction::RunQuery,
        GrantAction::ShareWithProvider,
        GrantAction::ShowInHost,
    ] {
        assert!(request.actions.contains(&action), "{action:?}");
    }
    assert!(request.leaves_device);
    assert_eq!(request.provider_name.as_deref(), Some("T3 Code"));
    // A window that opens now finds the question too.
    let Response::Bootstrap {
        access_requests, ..
    } = h.req(Request::Bootstrap).await.unwrap()
    else {
        panic!()
    };
    assert_eq!(access_requests, vec![request.clone()]);
    resolve(&h, &request, true).await.unwrap();
    assert!(call.await.unwrap().unwrap().contains("con_local-0"));
}

/// What one connection was allowed, read or opened is not the next one's.
#[tokio::test]
async fn each_connection_starts_without_access() {
    let mut h = Harness::new().await;
    let client = pair(&h, "Editor").await;
    let ticket = ticket_of(&client);
    let first = connect(&ticket).await.unwrap();
    let read = || run_call(PROD, "select id from events");
    let (text, grant) = allowed(&mut h, &first, read()).await;
    first.call(read()).await.unwrap();
    assert_eq!(h.confirm.prompt_count(), 1);

    let second = connect(&ticket).await.unwrap();
    assert_eq!(clients(&h).await[0].sessions, 2);
    let show = ToolCall::ShowResult {
        result_id: word_after(&text, "Result id: ").into(),
        chart: None,
    };
    let open = ToolCall::OpenWorkspace {
        artifact_id: word_after(&text, "Tab id: ").into(),
    };
    for call in [show, open] {
        first.call(call.clone()).await.unwrap();
        let foreign = second.call(call).await.unwrap_err();
        assert_eq!(foreign.code, ErrorCode::PermissionDenied);
    }
    let asked = spawn_client_call(&second, read());
    let request = next_access_request(&mut h.rx).await;
    resolve(&h, &request, false).await.unwrap();
    let refused = asked.await.unwrap().unwrap_err();
    assert_eq!(refused.code, ErrorCode::PermissionDenied);

    drop(first);
    let ended = next(&mut h.rx, |event| match event {
        ServiceEvent::Grant { grant } => Some(grant),
        _ => None,
    })
    .await;
    assert_eq!(ended.id, grant.id);
    assert!(ended.revoked_at.is_some());
    wait_until("one connection is left", async || {
        clients(&h).await[0].sessions == 1
    })
    .await;
    assert_eq!(
        outcomes(&h, "client").await,
        ["paired", "connected", "connected", "left"]
    );
}

fn show(text: &str, chart: Option<ChartSpec>) -> ToolCall {
    ToolCall::ShowResult {
        result_id: word_after(text, "Result id: ").into(),
        chart,
    }
}

async fn ticket_to(client: &Client, text: &str) -> ViewTicket {
    let answer = client.call(show(text, None)).await.unwrap();
    answer.ticket.expect("a ticket for the view")
}

fn page(ticket: &ViewTicket, page: u32) -> ViewRequest {
    ViewRequest {
        ticket: ticket.clone(),
        page,
    }
}

/// The view gets the rows, page by page. The answer to the agent only says that they are shown.
#[tokio::test]
async fn a_view_reads_the_result_with_the_ticket_of_its_answer() {
    let mut h = Harness::new().await;
    let most = defaults().limits.batch.max_rows;
    h.db(PROD).set_behavior(move |_| Behavior::Rows {
        rows: most as usize + 1,
        delay: Duration::ZERO,
    });
    let client = pair(&h, "Editor").await;
    let session = connect(&ticket_of(&client)).await.unwrap();
    let (text, _) = allowed(&mut h, &session, run_call(PROD, "select id from events")).await;
    let runs = h.db(PROD).executed().len();
    let columns: Vec<String> = text
        .split("\"id\":\"")
        .skip(1)
        .map(|rest| rest.split('"').next().unwrap().to_owned())
        .collect();
    let chart = ChartSpec {
        chart: ChartType::Bar,
        x_column_id: Some(columns[1].clone()),
        y_column_id: columns[0].clone(),
        series_column_id: None,
        title: "Events".into(),
        measure: "Events by kind".into(),
    };
    let answer = session
        .call(show(&text, Some(chart.clone())))
        .await
        .unwrap();
    assert!(!answer.text.contains(&format!("{PROD}-0")));
    let ticket = answer.ticket.unwrap();

    let first = session.view(page(&ticket, 0)).await.unwrap();
    assert_eq!((first.page, first.pages), (0, 2));
    assert_eq!(first.rows.len(), most as usize);
    assert_eq!(first.result.row_count, most + 1);
    assert_eq!(first.result.sql, "select id from events");
    assert_eq!(first.result.target.environment, Environment::Production);
    assert!(first.result.target.project.is_some());
    assert_eq!(first.result.chart, Some(chart));
    assert_eq!(first.result.view, ViewChoice::Chart);
    assert_eq!(
        first.artifact_id.unwrap().as_str(),
        word_after(&text, "Tab id: ")
    );
    let last = session.view(page(&ticket, 1)).await.unwrap();
    let expected = vec![
        Cell::int(i64::from(most)),
        Cell::text(format!("{PROD}-{most}")),
    ];
    assert_eq!(last.rows, [expected]);
    let none = session.view(page(&ticket, 2)).await.unwrap_err();
    assert_eq!(none.code, ErrorCode::InvalidRequest);
    // Nothing ran again, and nobody was asked again.
    assert_eq!(h.db(PROD).executed().len(), runs);
}

#[tokio::test]
async fn a_view_ends_with_its_connection_and_works_for_no_other() {
    let mut h = Harness::new().await;
    let (one, two) = (pair(&h, "Editor").await, pair(&h, "Other").await);
    let session = connect(&ticket_of(&one)).await.unwrap();
    let read = run_call(PROD, "select id from events");
    let (text, _) = allowed(&mut h, &session, read).await;
    let ticket = ticket_to(&session, &text).await;
    session.view(page(&ticket, 0)).await.unwrap();
    for client in [&one, &two] {
        let other = connect(&ticket_of(client)).await.unwrap();
        let refused = other.view(page(&ticket, 0)).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::ResultExpired);
    }
    let agent = h.service.tool_host(Actor::Agent {
        provider_id: PROVIDER.into(),
        thread_id: "thr_1".into(),
    });
    for host in [agent, h.service.tool_host(Actor::Person)] {
        let refused = host.view(page(&ticket, 0)).await.unwrap_err();
        assert_eq!(refused.code, ErrorCode::PermissionDenied);
    }
    remove(&h, &one).await.unwrap();
    let ended = session.view(page(&ticket, 0)).await.unwrap_err();
    assert_eq!(ended.code, ErrorCode::AppNotRunning);
}

#[tokio::test]
async fn revoking_a_grant_empties_an_open_view_without_asking_again() {
    let mut h = Harness::new().await;
    let client = pair(&h, "Editor").await;
    let session = connect(&ticket_of(&client)).await.unwrap();
    let read = run_call(PROD, "select id from events");
    let (text, grant) = allowed(&mut h, &session, read).await;
    let ticket = ticket_to(&session, &text).await;
    session.view(page(&ticket, 0)).await.unwrap();
    let grant_id = grant.id;
    h.req(Request::RevokeGrant { grant_id }).await.unwrap();
    // An answer at once. A question to the person would wait.
    let refused = session.view(page(&ticket, 0)).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::PermissionDenied);
}

/// The person closed the tab. Asking for it brings it back, and the window with it.
#[tokio::test]
async fn a_program_can_ask_the_window_to_show_its_tab() {
    let mut h = Harness::new().await;
    let client = pair(&h, "Editor").await;
    let session = connect(&ticket_of(&client)).await.unwrap();
    let read = run_call(PROD, "select id from events");
    let (text, _) = allowed(&mut h, &session, read).await;
    let artifact_id: ArtifactId = word_after(&text, "Tab id: ").into();
    let close = artifact_id.clone();
    h.req(Request::CloseArtifact { artifact_id: close })
        .await
        .unwrap();
    let open = ToolCall::OpenWorkspace {
        artifact_id: artifact_id.clone(),
    };
    session.call(open).await.unwrap();
    let shown = next(&mut h.rx, |event| match event {
        ServiceEvent::ArtifactRequested { artifact } => Some(artifact),
        _ => None,
    })
    .await;
    assert_eq!(shown.id, artifact_id);
}

/// A program, or a text in a database that steers it, must not take the screen again and again.
#[tokio::test]
async fn a_program_brings_the_window_forward_only_so_often() {
    let mut h = Harness::build(None, |options| options.pairing.openings_max = 2, false).await;
    let client = pair(&h, "Editor").await;
    let session = connect(&ticket_of(&client)).await.unwrap();
    let read = || run_call(PROD, "select id from events");
    let open = |text: &str| ToolCall::OpenWorkspace {
        artifact_id: word_after(text, "Tab id: ").into(),
    };
    let (text, _) = allowed(&mut h, &session, read()).await;
    session.call(open(&text)).await.unwrap();
    session.call(open(&text)).await.unwrap();
    let refused = session.call(open(&text)).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Busy);
    // A new connection of the same program does not start again from none.
    let again = connect(&ticket_of(&client)).await.unwrap();
    let (other, _) = allowed(&mut h, &again, read()).await;
    let refused = again.call(open(&other)).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::Busy);
    h.clock
        .advance(i64::from(defaults().pairing.opening_seconds));
    session.call(open(&text)).await.unwrap();
}

#[tokio::test]
async fn a_view_of_no_rows_is_empty_and_not_an_error() {
    let mut h = Harness::new().await;
    h.db(PROD).set_behavior(|_| Behavior::Rows {
        rows: 0,
        delay: Duration::ZERO,
    });
    let client = pair(&h, "Editor").await;
    let session = connect(&ticket_of(&client)).await.unwrap();
    let read = run_call(PROD, "select id from events");
    let (text, grant) = allowed(&mut h, &session, read).await;
    let ticket = ticket_to(&session, &text).await;
    let empty = session.view(page(&ticket, 0)).await.unwrap();
    assert_eq!((empty.pages, empty.result.row_count), (0, 0));
    assert!(empty.rows.is_empty() && !empty.result.columns.is_empty());
    let none = session.view(page(&ticket, 1)).await.unwrap_err();
    assert_eq!(none.code, ErrorCode::InvalidRequest);
    let grant_id = grant.id;
    h.req(Request::RevokeGrant { grant_id }).await.unwrap();
    let refused = session.view(page(&ticket, 0)).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::PermissionDenied);
}

#[tokio::test]
async fn revoking_a_grant_stops_the_next_fetch() {
    let mut h = Harness::new().await;
    let client = pair(&h, "Editor").await;
    let session = connect(&ticket_of(&client)).await.unwrap();
    let read = || run_call(PROD, "select id from events");
    let (text, grant) = allowed(&mut h, &session, read()).await;
    let grant_id = grant.id;
    h.req(Request::RevokeGrant { grant_id }).await.unwrap();
    let show = ToolCall::ShowResult {
        result_id: word_after(&text, "Result id: ").into(),
        chart: None,
    };
    let ended = session.call(show).await.unwrap_err();
    assert_eq!(ended.code, ErrorCode::PermissionDenied);
    let asked = spawn_client_call(&session, read());
    let request = next_access_request(&mut h.rx).await;
    resolve(&h, &request, false).await.unwrap();
    asked.await.unwrap().unwrap_err();
    assert_eq!(h.db(PROD).executed().len(), 1);
}

#[tokio::test]
async fn removing_a_program_ends_its_queries_questions_and_connections_at_once() {
    let mut h = Harness::new().await;
    let client = pair(&h, "Editor").await;
    let ticket = ticket_of(&client);
    let key = KeyFile::read(&ticket).unwrap();
    let (busy, asking) = (
        connect(&ticket).await.unwrap(),
        connect(&ticket).await.unwrap(),
    );
    let read = || run_call(PROD, "select id from events");
    allowed(&mut h, &busy, read()).await;
    h.db(PROD).set_behavior(|_| Behavior::Hang);
    let running = spawn_client_call(&busy, read());
    wait_until("the second query runs", async || {
        h.db(PROD).executed().len() == 2
    })
    .await;
    let waiting = spawn_client_call(&asking, read());
    let request = next_access_request(&mut h.rx).await;

    remove(&h, &client).await.unwrap();
    for call in [running, waiting] {
        let ended = call.await.unwrap().unwrap_err();
        assert_eq!(ended.code, ErrorCode::AppNotRunning);
    }
    // Nobody can still say yes for it.
    let late = resolve(&h, &request, true).await.unwrap_err();
    assert_eq!(late.code, ErrorCode::NotFound);
    let Response::ListGrants { grants } = h
        .req(Request::ListGrants {
            project_id: PROJECT.into(),
        })
        .await
        .unwrap()
    else {
        panic!()
    };
    assert!(grants.iter().all(|grant| grant.revoked_at.is_some()));
    wait_until("the query was stopped", async || {
        outcomes(&h, "query").await.len() == 2
    })
    .await;
    assert_ne!(outcomes(&h, "query").await[1], "finished");

    assert!(clients(&h).await.is_empty());
    assert!(!ticket.exists());
    let refused = Client::connect(&key.socket, key.key.expose(), defaults()).await;
    let Err(ConnectError::Refused(error)) = refused else {
        panic!("{refused:?}")
    };
    assert_eq!(error.code, ErrorCode::NotPaired);
    let again = remove(&h, &client).await.unwrap_err();
    assert_eq!(again.code, ErrorCode::NotFound);
}

/// Other hosts wait a minute or so. A person can need longer to read what is asked.
#[tokio::test]
async fn an_answer_counts_when_the_host_did_not_wait_for_it() {
    let mut h = Harness::new().await;
    let client = pair(&h, "Editor").await;
    let session = connect(&ticket_of(&client)).await.unwrap();
    let read = || run_call(PROD, "select id from events");
    let call = spawn_client_call(&session, read());
    let request = next_access_request(&mut h.rx).await;
    call.abort();
    assert!(call.await.unwrap_err().is_cancelled());
    // A second try waits for the same question.
    let again = spawn_client_call(&session, read());
    // It waits for the question that is open and does not ask another.
    let second = tokio::time::timeout(Duration::from_millis(50), next_access_request(&mut h.rx));
    assert!(second.await.is_err(), "a second question was asked");
    resolve(&h, &request, true).await.unwrap();
    again.await.unwrap().unwrap();
    assert_eq!(h.confirm.prompt_count(), 1);
    assert_eq!(
        h.db(PROD).executed().len(),
        1,
        "the first call was given up"
    );
}

#[tokio::test]
async fn a_call_the_host_gives_up_stops_its_query() {
    let mut h = Harness::new().await;
    let client = pair(&h, "Editor").await;
    let session = connect(&ticket_of(&client)).await.unwrap();
    let read = || run_call(PROD, "select id from events");
    allowed(&mut h, &session, read()).await;
    h.db(PROD).set_behavior(|_| Behavior::Hang);
    let call = spawn_client_call(&session, read());
    wait_until("the second query runs", async || {
        h.db(PROD).executed().len() == 2
    })
    .await;
    call.abort();
    next(&mut h.rx, |event| match event {
        ServiceEvent::Query {
            event: QueryEvent::Cancelled { .. },
        } => Some(()),
        _ => None,
    })
    .await;
    // The connection is not harmed.
    session.call(ToolCall::ListTargets {}).await.unwrap();
}

#[tokio::test]
async fn one_program_cannot_take_every_place() {
    let h = Harness::new().await;
    let client = pair(&h, "Editor").await;
    let ticket = ticket_of(&client);
    let mut open = Vec::new();
    for _ in 0..defaults().pairing.sessions_per_client_max {
        open.push(connect(&ticket).await.unwrap());
    }
    let Err(ConnectError::Refused(error)) = connect(&ticket).await else {
        panic!("one too many")
    };
    assert_eq!(error.code, ErrorCode::Busy);
    let other = pair(&h, "Other").await;
    connect(&ticket_of(&other)).await.unwrap();
    open.pop();
    wait_until("a place is free again", async || {
        connect(&ticket).await.is_ok()
    })
    .await;
}

#[tokio::test]
async fn a_pairing_outlives_the_app_and_its_access_does_not() {
    let mut h = Harness::new().await;
    let client = pair(&h, "Editor").await;
    let ticket = ticket_of(&client);
    let stray = ticket.with_file_name("cli_stray.json");
    std::fs::write(&stray, "{}").unwrap();
    let session = connect(&ticket).await.unwrap();
    allowed(&mut h, &session, run_call(PROD, "select id from events")).await;
    h.service.shutdown().await;
    let ended = session.call(ToolCall::ListTargets {}).await.unwrap_err();
    assert_eq!(ended.code, ErrorCode::AppNotRunning);
    let Err(ConnectError::Refused(closing)) = connect(&ticket).await else {
        panic!("closed")
    };
    assert_eq!(closing.code, ErrorCode::AppNotRunning);

    let mut h = h.restart().await;
    assert_eq!(clients(&h).await, vec![client]);
    assert!(!stray.exists());
    let session = connect(&ticket).await.unwrap();
    let asked = spawn_client_call(&session, run_call(PROD, "select id from events"));
    let request = next_access_request(&mut h.rx).await;
    resolve(&h, &request, false).await.unwrap();
    asked.await.unwrap().unwrap_err();
}

#[tokio::test]
async fn restricted_columns_and_writes_are_refused() {
    let mut h = Harness::new().await;
    let client = pair(&h, "Editor").await;
    let session = connect(&ticket_of(&client)).await.unwrap();
    allowed(&mut h, &session, run_call(PROD, "select id from accounts")).await;
    let before = h.db(PROD).executed().len();
    for sql in [
        "select recovery_code from accounts",
        "select recovery_code as id from accounts",
        "select * from accounts",
        "update accounts set country = 'x'",
        "drop table accounts",
        "select 1; select 2",
    ] {
        session.call(run_call(PROD, sql)).await.unwrap_err();
    }
    assert_eq!(h.db(PROD).executed().len(), before);
}

/// The host that serves a connection does nothing more once the connection has ended.
#[tokio::test]
async fn a_host_that_was_left_answers_nothing() {
    let h = Harness::new().await;
    let client = pair(&h, "Editor").await;
    let host: Arc<dyn ToolHost> = h.service.open_client(&client.id).await.unwrap();
    host.call(ToolCall::ListTargets {}).await.unwrap();
    host.left().await;
    let ended = host.call(ToolCall::ListTargets {}).await.unwrap_err();
    assert_eq!(ended.code, ErrorCode::NotPaired);
    let made_up = h.service.tool_host(Actor::ExternalClient {
        client_id: client.id.clone(),
        session_id: ClientSessionId::generate(),
        name: client.name.clone(),
    });
    assert!(made_up.call(ToolCall::ListTargets {}).await.is_err());
}

/// Without a question the answer comes at once. A question nobody answers takes longer than this.
async fn answer_without_asking(client: &Arc<Client>, call: ToolCall) -> ServiceError {
    let answer = tokio::time::timeout(Duration::from_secs(2), client.call(call));
    answer.await.expect("a person was asked").unwrap_err()
}

async fn say_no(h: &mut Harness, client: &Arc<Client>, call: ToolCall) {
    let asked = spawn_client_call(client, call);
    let request = next_access_request(&mut h.rx).await;
    resolve(h, &request, false).await.unwrap();
    let refused = asked.await.unwrap().unwrap_err();
    assert_eq!(refused.code, ErrorCode::PermissionDenied);
}

#[tokio::test]
async fn a_no_counts_for_the_whole_program_for_a_while() {
    let mut h = Harness::new().await;
    let ticket = ticket_of(&pair(&h, "Editor").await);
    let session = connect(&ticket).await.unwrap();
    let events = || run_call(PROD, "select id from events");
    say_no(&mut h, &session, events()).await;

    // Neither a new connection nor a wider question gets around it.
    let other = connect(&ticket).await.unwrap();
    let wider = run_call(
        PROD,
        "select e.id from events e join accounts a on a.id = e.id",
    );
    for (client, call) in [(&session, events()), (&other, events()), (&other, wider)] {
        let refused = answer_without_asking(client, call).await;
        assert_eq!(refused.code, ErrorCode::PermissionDenied);
        assert!(refused.message.contains("did not ask again"), "{refused:?}");
    }
    // Something else is a new question, and another program has its own.
    let accounts = run_call(PROD, "select id from accounts");
    say_no(&mut h, &session, accounts).await;
    let second = connect(&ticket_of(&pair(&h, "Other").await)).await.unwrap();
    allowed(&mut h, &second, events()).await;

    h.clock
        .advance(i64::from(defaults().pairing.refusal_seconds));
    allowed(&mut h, &session, events()).await;
}

#[tokio::test]
async fn a_program_that_hears_no_too_often_can_ask_nothing_until_a_yes_or_later() {
    let mut h = Harness::build(None, |options| options.pairing.refusals_max = 2, false).await;
    let session = connect(&ticket_of(&pair(&h, "Editor").await))
        .await
        .unwrap();
    let read = |connection, table: &str| run_call(connection, &format!("select id from {table}"));
    say_no(&mut h, &session, read(PROD, "events")).await;
    // A yes starts the count again.
    allowed(&mut h, &session, read(PROD, "accounts")).await;
    say_no(&mut h, &session, read(PROD, "events")).await;
    say_no(&mut h, &session, read(SANDBOX, "events")).await;
    let refused = answer_without_asking(&session, read(SANDBOX, "accounts")).await;
    assert!(refused.message.contains("2 times"), "{refused:?}");
    // What was allowed stays allowed.
    session.call(read(PROD, "accounts")).await.unwrap();
}

#[tokio::test]
async fn a_no_also_answers_the_same_question_of_another_connection() {
    let mut h = Harness::new().await;
    let ticket = ticket_of(&pair(&h, "Editor").await);
    let (one, two) = (
        connect(&ticket).await.unwrap(),
        connect(&ticket).await.unwrap(),
    );
    let read = || run_call(PROD, "select id from events");
    let (first, second) = (
        spawn_client_call(&one, read()),
        spawn_client_call(&two, read()),
    );
    let request = next_access_request(&mut h.rx).await;
    next_access_request(&mut h.rx).await;
    resolve(&h, &request, false).await.unwrap();
    for asked in [first, second] {
        let refused = asked.await.unwrap().unwrap_err();
        assert_eq!(refused.code, ErrorCode::PermissionDenied);
        assert!(refused.message.contains("denied"), "{refused:?}");
    }
}

#[tokio::test]
async fn a_program_leaves_only_so_many_drafts() {
    let mut h = Harness::build(None, |options| options.pairing.drafts_max = 1, false).await;
    let session = connect(&ticket_of(&pair(&h, "Editor").await))
        .await
        .unwrap();
    let draft = || ToolCall::ProposeChange {
        connection_id: PROD.into(),
        title: "Fix".into(),
        intent: "Correct one row.".into(),
        sql: "update accounts set country = 'x' where id = 1".into(),
    };
    session.call(draft()).await.unwrap();
    let proposal = next(&mut h.rx, |event| match event {
        ServiceEvent::Proposal { proposal } => Some(proposal),
        _ => None,
    })
    .await;
    let full = session.call(draft()).await.unwrap_err();
    assert_eq!(full.code, ErrorCode::Busy);
    let proposal_id = proposal.id;
    h.req(Request::DiscardProposal { proposal_id })
        .await
        .unwrap();
    session.call(draft()).await.unwrap();
}

#[tokio::test]
async fn a_person_never_waits_for_the_queries_of_a_program() {
    let mut h = Harness::build(
        None,
        |options| options.limits.concurrent_queries_per_target = 2,
        false,
    )
    .await;
    let session = connect(&ticket_of(&pair(&h, "Editor").await))
        .await
        .unwrap();
    let read = || run_call(PROD, "select id from events");
    allowed(&mut h, &session, read()).await;
    h.db(PROD).set_behavior(|sql| {
        if sql.contains("events") {
            Behavior::Hang
        } else {
            Behavior::Rows {
                rows: 1,
                delay: Duration::ZERO,
            }
        }
    });
    let waiting: Vec<_> = (0..4)
        .map(|_| spawn_client_call(&session, read()))
        .collect();
    wait_until("a query of the program runs", async || {
        h.db(PROD).executed().len() == 2
    })
    .await;
    let artifact = h.artifact(PROD).await;
    let sql = "select id from accounts";
    h.run(&artifact.id, sql).await.unwrap();
    wait_until("the person's query runs", async || {
        h.db(PROD).executed().iter().any(|ran| ran.contains(sql))
    })
    .await;
    assert_eq!(h.db(PROD).executed().len(), 3, "the others still wait");
    for call in waiting {
        call.abort();
    }
}

#[tokio::test]
async fn a_removal_that_could_not_be_stored_still_takes_the_key_away() {
    let h = Harness::new().await;
    let client = pair(&h, "Editor").await;
    let ticket = ticket_of(&client);
    let key = KeyFile::read(&ticket).unwrap();
    let raw = rusqlite::Connection::open(h.dir.join("mirno.sqlite3")).unwrap();
    raw.execute_batch("ALTER TABLE clients RENAME TO away")
        .unwrap();
    remove(&h, &client).await.unwrap_err();
    assert!(!ticket.exists());
    assert!(
        Client::connect(&key.socket, key.key.expose(), defaults())
            .await
            .is_err()
    );
    // It is still listed, so the person can try again.
    raw.execute_batch("ALTER TABLE away RENAME TO clients")
        .unwrap();
    drop(raw);
    let h = h.restart().await;
    assert_eq!(clients(&h).await.len(), 1);
    // A copy of the key does not work after a restart either.
    let Err(ConnectError::Refused(refused)) =
        Client::connect(&key.socket, key.key.expose(), defaults()).await
    else {
        panic!("let in with a removed key")
    };
    assert_eq!(refused.code, ErrorCode::NotPaired);
    remove(&h, &client).await.unwrap();
    assert!(clients(&h).await.is_empty());
}

/// Adds a connection to a project of its own and pairs a program with that project.
async fn paired_with(h: &Harness, reads: AgentReads) -> (ConnectionId, Arc<Client>) {
    h.connector.add("db.test:5432", FakeDb::new("db.test:5432"));
    let ask = async |request| {
        let envelope = SetupRequestEnvelope {
            protocol: PROTOCOL_VERSION,
            request_id: "setup-1".into(),
            request,
        };
        match h.setup.handle(envelope).await.outcome {
            SetupOutcome::Ok { response } => *response,
            SetupOutcome::Error { error } => panic!("{error:?}"),
        }
    };
    let made = ask(SetupRequest::CreateProject {
        name: "Mine".into(),
    })
    .await;
    let SetupResponse::CreateProject { project } = made else {
        panic!("{made:?}")
    };
    let saved = ask(SetupRequest::SaveDraft {
        draft: ConnectionDraft {
            connection_id: None,
            project_id: Some(project.id.clone()),
            base_revision: None,
            name: "Shop".into(),
            environment: Environment::Local,
            endpoint: DraftEndpoint::Mysql {
                server: DraftServer {
                    host: "db.test".into(),
                    port: 5432,
                    database: "main".into(),
                    schema: None,
                    user: "reader".into(),
                    change_user: None,
                    tls: DraftTls::Verify { ca_file: None },
                    ssh: None,
                },
            },
            agent_reads: reads,
            restricted_columns: vec![],
            follows_replaced: false,
        },
        secrets: DraftSecrets {
            password: SecretChange::Keep,
            change_password: SecretChange::Keep,
            ssh_passphrase: SecretChange::Keep,
        },
        accept_database: None,
        keep_secrets_for_session_only: false,
        create_accounts: false,
    })
    .await;
    let SetupResponse::SaveDraft { connection, .. } = saved else {
        panic!("{saved:?}")
    };
    let client = try_pair(h, project.id.as_str(), "T3 Code").await.unwrap();
    let client = connect(&ticket_of(&client)).await.unwrap();
    (connection.id, client)
}

#[tokio::test]
async fn a_program_is_asked_about_where_agents_are_not() {
    let mut h = Harness::new().await;
    let (connection, client) = paired_with(&h, AgentReads::WithoutAsking).await;
    let sql = "select id, name from events";
    let (_, grant) = allowed(&mut h, &client, run_call(connection.as_str(), sql)).await;
    assert_eq!(h.confirm.prompt_count(), 1);
    assert_eq!(grant.tables.len(), 1, "and only for the table it named");
}

#[tokio::test]
async fn a_program_cannot_use_a_connection_closed_to_agents() {
    let h = Harness::new().await;
    let (connection, client) = paired_with(&h, AgentReads::Never).await;
    let call = run_call(connection.as_str(), "select id, name from events");
    let error = client.call(call).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::PermissionDenied);
    assert_eq!(h.confirm.prompt_count(), 0);
    let targets = client.call(ToolCall::ListTargets {}).await.unwrap();
    assert!(!targets.text.contains("Shop"), "{}", targets.text);
}
