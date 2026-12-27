#![allow(clippy::expect_used, clippy::unwrap_used)]

use async_trait::async_trait;
use mirno_contracts::{
    ErrorCode, ServiceError, ToolCall, ToolOutput, ToolView, ViewPage, ViewRequest, defaults,
};
use mirno_link::{
    Client, ConnectError, Guest, Key, KeyFile, LinkServer, Pass, ToolHost, open_silently, who_is,
};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::Notify,
};

/// What the tests need from the system they run on.
#[cfg_attr(unix, path = "system/unix.rs")]
#[cfg_attr(windows, path = "system/windows.rs")]
mod system;

/// Answers with its own name. A search for "wait" never answers, and one for "much" too much.
struct Named {
    name: &'static str,
    waiting: Notify,
    dropped: Arc<AtomicUsize>,
}

struct CountDrop(Arc<AtomicUsize>);
impl Drop for CountDrop {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[async_trait]
impl ToolHost for Named {
    async fn call(&self, call: ToolCall) -> Result<ToolOutput, ServiceError> {
        match call {
            ToolCall::SearchSchema { query, .. } if query == "wait" => {
                let _held = CountDrop(Arc::clone(&self.dropped));
                self.waiting.notify_one();
                std::future::pending().await
            }
            ToolCall::SearchSchema { query, .. } if query == "much" => Ok(ToolOutput {
                text: "x".repeat(defaults().link.message_max_bytes),
                view: None,
                ticket: None,
            }),
            ToolCall::SearchSchema { .. } => Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "Access to this database was not granted.",
            )),
            _ => Ok(ToolOutput {
                text: self.name.to_owned(),
                view: Some(ToolView::Targets { targets: vec![] }),
                ticket: None,
            }),
        }
    }

    /// Holds one page, of a result with its own name.
    async fn view(&self, request: ViewRequest) -> Result<ViewPage, ServiceError> {
        if request.page > 0 {
            return Err(ServiceError::new(
                ErrorCode::InvalidRequest,
                "No such page.",
            ));
        }
        Ok(page_of(self.name))
    }
}

fn page_of(title: &str) -> ViewPage {
    serde_json::from_value(serde_json::json!({
        "result": {
            "schema": "mirno.result/1", "sample": false, "title": title,
            "target": {
                "name": "Local", "project": null, "environment": "local",
                "permission": "readOnly", "snapshotAt": null
            },
            "sql": "select 1", "params": [], "note": null,
            "executedAt": "2026-12-22T09:00:00Z", "columns": [], "rowCount": 1,
            "truncated": false, "chart": null, "view": "table"
        },
        "artifactId": null, "page": 0, "pages": 1, "rows": [[]]
    }))
    .unwrap()
}

fn named(name: &'static str) -> Arc<Named> {
    Arc::new(Named {
        name,
        waiting: Notify::new(),
        dropped: Arc::default(),
    })
}

fn search(query: &str) -> ToolCall {
    ToolCall::SearchSchema {
        connection_id: serde_json::from_value("con_a".into()).unwrap(),
        query: query.to_owned(),
    }
}

async fn start(dir: &Path) -> LinkServer {
    LinkServer::start(dir, defaults()).await.expect("listens")
}

/// Lets in the program these tests run in.
fn this_program(caller: u32) -> bool {
    Some(caller) == who_is(std::process::id())
}

/// A key for the program these tests run in.
fn admit(server: &LinkServer, host: Arc<Named>) -> Pass {
    let pass = server.admit(host);
    pass.hand_to(this_program);
    pass
}

async fn connect(socket: &Path, key: &str) -> Result<Client, ConnectError> {
    Client::connect(socket, key, defaults()).await
}

async fn text(client: &Client, call: ToolCall) -> String {
    client.call(call).await.unwrap().text
}

#[tokio::test]
async fn a_key_reaches_only_its_own_host() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let (one, two) = (admit(&server, named("one")), admit(&server, named("two")));
    assert_ne!(one.key(), two.key());
    let first = connect(one.socket(), one.key()).await.unwrap();
    let second = connect(two.socket(), two.key()).await.unwrap();
    assert_eq!(text(&first, ToolCall::ListTargets {}).await, "one");
    assert_eq!(text(&second, ToolCall::ListTargets {}).await, "two");
    let refused = first.call(search("x")).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::PermissionDenied);
}

/// A call and a page wait for their own answers on one connection.
#[tokio::test]
async fn a_view_gets_its_page_and_a_call_its_text() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let pass = admit(&server, named("one"));
    let client = connect(pass.socket(), pass.key()).await.unwrap();
    let request = |page| ViewRequest {
        ticket: "vtk_1".into(),
        page,
    };
    let (page, answer) = tokio::join!(
        client.view(request(0)),
        client.call(ToolCall::ListTargets {})
    );
    assert_eq!(page.unwrap(), page_of("one"));
    assert_eq!(answer.unwrap().text, "one");
    let error = client.view(request(1)).await.unwrap_err();
    assert_eq!(error.code, ErrorCode::InvalidRequest);
}

#[tokio::test]
async fn a_wrong_key_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let pass = admit(&server, named("one"));
    let other = pass.key().replace(|c: char| c.is_ascii_digit(), "0");
    for key in ["", "guess", &other] {
        assert!(matches!(
            connect(pass.socket(), key).await,
            Err(ConnectError::Refused(_))
        ));
    }
}

/// Someone who reads the key later finds a used one.
#[tokio::test]
async fn a_key_opens_one_connection() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let pass = admit(&server, named("one"));
    let first = connect(pass.socket(), pass.key()).await.unwrap();
    assert!(matches!(
        connect(pass.socket(), pass.key()).await,
        Err(ConnectError::Refused(_))
    ));
    assert_eq!(text(&first, ToolCall::ListTargets {}).await, "one");
}

/// Someone who reads the key first cannot use it, and does not spoil it either.
#[tokio::test]
async fn a_key_is_only_for_the_program_it_was_handed_to() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let pass = server.admit(named("one"));
    pass.hand_to(|caller| !this_program(caller));
    assert!(matches!(
        connect(pass.socket(), pass.key()).await,
        Err(ConnectError::Refused(_))
    ));
    pass.hand_to(this_program);
    assert!(connect(pass.socket(), pass.key()).await.is_ok());
}

#[tokio::test]
async fn a_program_that_connects_before_it_is_known_waits() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let pass = server.admit(named("one"));
    let connecting = connect(pass.socket(), pass.key());
    tokio::pin!(connecting);
    let early = tokio::time::timeout(Duration::from_millis(100), &mut connecting).await;
    assert!(early.is_err(), "nobody is let in yet");
    pass.hand_to(this_program);
    assert!(connecting.await.is_ok());
}

/// One message that is too long is an error of that call and not the end of the link.
#[tokio::test]
async fn too_much_text_fails_one_call_only() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let pass = admit(&server, named("one"));
    let client = connect(pass.socket(), pass.key()).await.unwrap();
    let long = "x".repeat(defaults().link.message_max_bytes);
    for query in ["much", &long] {
        let error = client.call(search(query)).await.unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert_eq!(text(&client, ToolCall::ListTargets {}).await, "one");
    }
}

#[tokio::test]
async fn an_ended_key_stops_calls_and_admits_nobody() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let host = named("one");
    let pass = admit(&server, host.clone());
    let (socket, key) = (pass.socket().to_owned(), pass.key().to_owned());
    let client = Arc::new(connect(&socket, &key).await.unwrap());
    let asking = tokio::spawn({
        let client = Arc::clone(&client);
        async move { client.call(search("wait")).await }
    });
    host.waiting.notified().await;
    assert_eq!(host.dropped.load(Ordering::SeqCst), 0);
    pass.end().await;
    // Already stopped when `end` returns, not some time later.
    assert_eq!(host.dropped.load(Ordering::SeqCst), 1);
    let ended = asking.await.unwrap().unwrap_err();
    assert_eq!(ended.code, ErrorCode::AppNotRunning);
    assert!(client.call(ToolCall::ListTargets {}).await.is_err());
    assert!(matches!(
        connect(&socket, &key).await,
        Err(ConnectError::Refused(_))
    ));
}

#[tokio::test]
async fn a_dropped_pass_is_an_ended_key() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let pass = admit(&server, named("one"));
    let (socket, key) = (pass.socket().to_owned(), pass.key().to_owned());
    drop(pass);
    assert!(matches!(
        connect(&socket, &key).await,
        Err(ConnectError::Refused(_))
    ));
}

#[tokio::test]
async fn only_this_user_can_open_the_folder_and_socket() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(&defaults().link.folder);
    std::fs::create_dir(&folder).unwrap();
    system::open_to_others(&folder);
    let server = start(dir.path()).await;
    let pass = admit(&server, named("one"));
    system::assert_private(&folder);
    system::assert_private(pass.socket());
}

#[tokio::test]
async fn a_folder_that_is_a_link_is_refused() {
    let (dir, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let folder = dir.path().join(&defaults().link.folder);
    system::link_to(elsewhere.path(), &folder);
    assert!(LinkServer::start(dir.path(), defaults()).await.is_err());
}

#[tokio::test]
async fn a_socket_left_behind_is_replaced_and_one_in_use_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(&defaults().link.folder);
    std::fs::create_dir(&folder).unwrap();
    let socket = folder.join(&defaults().link.socket);
    system::leave_behind(&socket).await;
    assert!(socket.exists());
    let server = start(dir.path()).await;
    assert!(LinkServer::start(dir.path(), defaults()).await.is_err());
    let pass = admit(&server, named("one"));
    assert!(connect(&socket, pass.key()).await.is_ok());
    drop(server);
    assert!(!socket.exists());
}

#[tokio::test]
async fn something_else_in_the_place_of_the_socket_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("link/mirno.sock");
    std::fs::create_dir_all(&socket).unwrap();
    assert!(LinkServer::start(dir.path(), defaults()).await.is_err());
    assert!(socket.is_dir());
}

/// The app is told at once, also when no call is open.
#[tokio::test]
async fn a_client_that_is_dropped_leaves() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let (key, lobby) = (Key::generate(), lobby(false));
    let _standing = server.admit_paired(key.digest(), lobby.clone());
    let client = connect(&dir.path().join("link/mirno.sock"), key.expose()).await;
    drop(client.unwrap());
    let left = async {
        while lobby.left.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), left)
        .await
        .expect("leaves");
}

#[tokio::test]
async fn nothing_but_a_greeting_is_understood_first() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let pass = admit(&server, named("one"));
    let too_long = vec![b'x'; defaults().link.message_max_bytes + 1];
    for first in [
        b"{\"kind\":\"call\",\"id\":0,\"call\":{\"tool\":\"list_targets\",\"arguments\":{}}}\n"
            .to_vec(),
        b"nonsense\n".to_vec(),
        too_long,
    ] {
        let (mut reader, mut writer) = open_silently(pass.socket(), defaults()).await.unwrap();
        // The server may hang up before it has read everything.
        let _ = writer.write_all(&first).await;
        let mut answer = Vec::new();
        let read = reader.read_to_end(&mut answer);
        let _ = tokio::time::timeout(Duration::from_secs(5), read)
            .await
            .expect("hangs up");
        assert!(!String::from_utf8_lossy(&answer).contains("one"));
    }
}

#[tokio::test]
async fn an_answer_holds_text_and_never_the_view() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let pass = admit(&server, named("one"));
    let (mut reader, mut writer) = open_silently(pass.socket(), defaults()).await.unwrap();
    let hello = format!(
        "{{\"kind\":\"hello\",\"version\":3,\"key\":\"{}\"}}\n{}\n",
        pass.key(),
        r#"{"kind":"call","id":7,"call":{"tool":"list_targets","arguments":{}}}"#
    );
    writer.write_all(hello.as_bytes()).await.unwrap();
    let mut seen = String::new();
    while seen.lines().count() < 2 || !seen.ends_with('\n') {
        let mut part = [0u8; 512];
        let read = reader.read(&mut part).await.unwrap();
        assert!(read > 0, "hung up after {seen}");
        seen.push_str(std::str::from_utf8(&part[..read]).unwrap());
    }
    assert_eq!(
        seen,
        "{\"kind\":\"welcome\"}\n{\"kind\":\"answer\",\"id\":7,\"text\":\"one\",\"ticket\":null}\n"
    );
}

#[tokio::test]
async fn no_app_is_not_running() {
    let dir = tempfile::tempdir().unwrap();
    assert!(matches!(
        connect(&dir.path().join("none.sock"), "key").await,
        Err(ConnectError::NotRunning)
    ));
}

/// Makes a host for each connection and counts those that were left.
struct Lobby {
    arrived: AtomicUsize,
    left: Arc<AtomicUsize>,
    refuse: bool,
}

struct Visitor {
    number: usize,
    named: Arc<Named>,
    left: Arc<AtomicUsize>,
}

#[async_trait]
impl ToolHost for Visitor {
    async fn call(&self, call: ToolCall) -> Result<ToolOutput, ServiceError> {
        let mut output = self.named.call(call).await?;
        output.text.push_str(&self.number.to_string());
        Ok(output)
    }
    async fn left(&self) {
        // Every call has stopped by now.
        assert_eq!(Arc::strong_count(&self.named), 1);
        self.left.fetch_add(1, Ordering::SeqCst);
    }
}

#[async_trait]
impl Guest for Lobby {
    async fn arrive(&self) -> Result<Arc<dyn ToolHost>, ServiceError> {
        if self.refuse {
            return Err(ServiceError::new(ErrorCode::NotPaired, "Not any more."));
        }
        Ok(Arc::new(Visitor {
            number: self.arrived.fetch_add(1, Ordering::SeqCst),
            named: named("visitor "),
            left: Arc::clone(&self.left),
        }))
    }
}

fn lobby(refuse: bool) -> Arc<Lobby> {
    Arc::new(Lobby {
        arrived: AtomicUsize::new(0),
        left: Arc::default(),
        refuse,
    })
}

#[tokio::test]
async fn a_standing_key_makes_a_host_for_each_connection() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let (key, lobby) = (Key::generate(), lobby(false));
    let standing = server.admit_paired(key.digest(), lobby.clone());
    let socket = dir.path().join("link/mirno.sock");
    let one = connect(&socket, key.expose()).await.unwrap();
    let two = connect(&socket, key.expose()).await.unwrap();
    let list = || ToolCall::ListTargets {};
    assert_eq!(text(&one, list()).await, "visitor 0");
    assert_eq!(text(&two, list()).await, "visitor 1");
    assert!(one.is_open());
    let waiting = tokio::spawn(async move { one.call(search("wait")).await });
    tokio::time::sleep(Duration::from_millis(50)).await;
    standing.end().await;
    // Both were left when `end` returns, not some time later.
    assert_eq!(lobby.left.load(Ordering::SeqCst), 2);
    assert!(waiting.await.unwrap().is_err());
    assert!(two.call(list()).await.is_err());
    assert!(!two.is_open());
}

#[tokio::test]
async fn an_unknown_key_is_not_judged_before_all_are_there() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let socket = dir.path().join("link/mirno.sock");
    for (complete, code) in [
        (false, ErrorCode::AppNotRunning),
        (true, ErrorCode::NotPaired),
        (false, ErrorCode::AppNotRunning),
    ] {
        server.set_complete(complete);
        let Err(ConnectError::Refused(error)) = connect(&socket, "unknown").await else {
            panic!("let in")
        };
        assert_eq!(error.code, code);
    }
    // The digest is no key.
    let key = Key::generate();
    let _standing = server.admit_paired(key.digest(), lobby(false));
    assert!(connect(&socket, key.digest().as_str()).await.is_err());
}

#[tokio::test]
async fn a_guest_that_is_refused_is_told_why() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let key = Key::generate();
    let _standing = server.admit_paired(key.digest(), lobby(true));
    let refused = connect(&dir.path().join("link/mirno.sock"), key.expose()).await;
    let Err(ConnectError::Refused(error)) = refused else {
        panic!("let in")
    };
    assert_eq!(error.message, "Not any more.");
}

#[tokio::test]
async fn a_call_that_is_dropped_stops_on_the_other_side() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let host = named("one");
    let pass = admit(&server, host.clone());
    let client = Arc::new(connect(pass.socket(), pass.key()).await.unwrap());
    let asking = tokio::spawn({
        let client = Arc::clone(&client);
        async move { client.call(search("wait")).await }
    });
    host.waiting.notified().await;
    asking.abort();
    let stopped = async {
        while host.dropped.load(Ordering::SeqCst) == 0 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), stopped)
        .await
        .expect("stops");
    assert_eq!(text(&client, ToolCall::ListTargets {}).await, "one");
}

#[tokio::test]
async fn too_many_open_calls_are_refused_and_the_link_stays() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let pass = admit(&server, named("one"));
    let client = Arc::new(connect(pass.socket(), pass.key()).await.unwrap());
    let limit = defaults().link.calls_waiting_max;
    let mut calls = tokio::task::JoinSet::new();
    for _ in 0..=limit {
        let client = Arc::clone(&client);
        calls.spawn(async move { client.call(search("wait")).await });
    }
    let refused = calls.join_next().await.unwrap().unwrap().unwrap_err();
    assert_eq!(refused.code, ErrorCode::Busy);
    calls.shutdown().await;
    let answered = async {
        while client.call(ToolCall::ListTargets {}).await.is_err() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), answered)
        .await
        .expect("has places again");
}

/// Counts the calls that reach it and holds each of them.
#[derive(Default)]
struct Holding {
    asked: AtomicUsize,
}

#[async_trait]
impl ToolHost for Holding {
    async fn call(&self, _call: ToolCall) -> Result<ToolOutput, ServiceError> {
        self.asked.fetch_add(1, Ordering::SeqCst);
        std::future::pending().await
    }
}

/// A program that sends call after call and never reads an answer is held back: its calls beyond
/// the limit are refused, the refusals cannot be written, and nothing more is read from it.
#[tokio::test]
async fn a_program_that_reads_no_answers_cannot_pile_calls_up() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let host = Arc::new(Holding::default());
    let pass = server.admit(host.clone());
    pass.hand_to(this_program);
    let (mut reader, mut writer) = open_silently(pass.socket(), defaults()).await.unwrap();
    let hello = format!(
        "{{\"kind\":\"hello\",\"version\":3,\"key\":\"{}\"}}\n",
        pass.key()
    );
    writer.write_all(hello.as_bytes()).await.unwrap();
    let mut welcome = [0_u8; 64];
    let read = reader.read(&mut welcome).await.unwrap();
    assert!(String::from_utf8_lossy(&welcome[..read]).contains("welcome"));

    let limits = &defaults().link;
    // Far more than the sockets can hold between them.
    let sent = Arc::new(AtomicUsize::new(0));
    let total = 200_000;
    let sending = tokio::spawn({
        let sent = Arc::clone(&sent);
        async move {
            for id in 0..total {
                let line = format!(
                    "{{\"kind\":\"call\",\"id\":{id},\"call\":{{\"tool\":\"list_targets\",\"arguments\":{{}}}}}}\n"
                );
                if writer.write_all(line.as_bytes()).await.is_err() {
                    return writer;
                }
                sent.fetch_add(1, Ordering::SeqCst);
            }
            writer
        }
    });
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert!(!sending.is_finished(), "the server went on reading");
    let reached = host.asked.load(Ordering::SeqCst);
    assert_eq!(reached, limits.calls_per_connection_max);
    let after = sent.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(sent.load(Ordering::SeqCst), after, "reading has stopped");
    sending.abort();
    pass.end().await;
}

#[tokio::test]
async fn a_key_file_is_private_and_goes_with_its_program() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let key = Key::generate();
    server.write_key_file("cli_1", &key).unwrap();
    server.write_key_file("cli_2", &key).unwrap();
    let path = server.key_file_path("cli_1");
    system::assert_private(&path);
    assert!(KeyFile::read(&path).unwrap().key == key);
    assert!(
        server.write_key_file("cli_1", &key).is_err(),
        "never replaced"
    );
    server.sweep_key_files(&["cli_1"]);
    assert!(path.exists() && !server.key_file_path("cli_2").exists());
    server.remove_key_file("cli_1").unwrap();
    server.remove_key_file("cli_1").unwrap();
    assert!(!path.exists());
}

/// The path comes from the settings of another program, so it can be anything.
#[tokio::test]
async fn only_a_small_plain_file_is_read_as_a_key_file() {
    let dir = tempfile::tempdir().unwrap();
    let large = dir.path().join("large.json");
    std::fs::write(&large, vec![b' '; 1024 * 1024]).unwrap();
    for path in [dir.path(), &large] {
        assert!(KeyFile::read(path).is_err(), "{}", path.display());
    }
}
