#![cfg(unix)]
#![allow(clippy::expect_used, clippy::unwrap_used)]

use async_trait::async_trait;
use mirno_contracts::{ErrorCode, ServiceError, ToolCall, ToolOutput, ToolView, defaults};
use mirno_link::{Client, ConnectError, LinkServer, Pass, ToolHost};
use std::{
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    sync::Notify,
};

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
            }),
            ToolCall::SearchSchema { .. } => Err(ServiceError::new(
                ErrorCode::PermissionDenied,
                "Access to this database was not granted.",
            )),
            _ => Ok(ToolOutput {
                text: self.name.to_owned(),
                view: Some(ToolView::Targets { targets: vec![] }),
            }),
        }
    }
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

fn own_group() -> u32 {
    let group = rustix::process::getpgrp().as_raw_nonzero().get();
    u32::try_from(group).unwrap()
}

/// A key for the program these tests run in.
fn admit(server: &LinkServer, host: Arc<Named>) -> Pass {
    let pass = server.admit(host);
    pass.hand_to(own_group());
    pass
}

async fn connect(socket: &Path, key: &str) -> Result<Client, ConnectError> {
    Client::connect(socket, key, defaults()).await
}

#[tokio::test]
async fn a_key_reaches_only_its_own_host() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let (one, two) = (admit(&server, named("one")), admit(&server, named("two")));
    assert_ne!(one.key(), two.key());
    let first = connect(one.socket(), one.key()).await.unwrap();
    let second = connect(two.socket(), two.key()).await.unwrap();
    assert_eq!(first.call(ToolCall::ListTargets {}).await.unwrap(), "one");
    assert_eq!(second.call(ToolCall::ListTargets {}).await.unwrap(), "two");
    let refused = first.call(search("x")).await.unwrap_err();
    assert_eq!(refused.code, ErrorCode::PermissionDenied);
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
    assert_eq!(first.call(ToolCall::ListTargets {}).await.unwrap(), "one");
}

/// Someone who reads the key first cannot use it, and does not spoil it either.
#[tokio::test]
async fn a_key_is_only_for_the_program_it_was_handed_to() {
    let dir = tempfile::tempdir().unwrap();
    let server = start(dir.path()).await;
    let pass = server.admit(named("one"));
    let mut other = tokio::process::Command::new("/bin/sleep")
        .arg("30")
        .process_group(0)
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    pass.hand_to(other.id().unwrap());
    assert!(matches!(
        connect(pass.socket(), pass.key()).await,
        Err(ConnectError::Refused(_))
    ));
    pass.hand_to(own_group());
    assert!(connect(pass.socket(), pass.key()).await.is_ok());
    other.kill().await.unwrap();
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
    pass.hand_to(own_group());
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
        assert_eq!(client.call(ToolCall::ListTargets {}).await.unwrap(), "one");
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
    std::fs::set_permissions(&folder, std::fs::Permissions::from_mode(0o755)).unwrap();
    let server = start(dir.path()).await;
    let pass = admit(&server, named("one"));
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&folder), 0o700);
    assert_eq!(mode(pass.socket()), 0o600);
}

#[tokio::test]
async fn a_folder_that_is_a_link_is_refused() {
    let (dir, elsewhere) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
    let folder = dir.path().join(&defaults().link.folder);
    std::os::unix::fs::symlink(elsewhere.path(), folder).unwrap();
    assert!(LinkServer::start(dir.path(), defaults()).await.is_err());
}

#[tokio::test]
async fn a_socket_left_behind_is_replaced_and_one_in_use_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(&defaults().link.folder);
    std::fs::create_dir(&folder).unwrap();
    let socket = folder.join(&defaults().link.socket);
    drop(std::os::unix::net::UnixListener::bind(&socket).unwrap());
    assert!(socket.exists());
    let server = start(dir.path()).await;
    assert!(LinkServer::start(dir.path(), defaults()).await.is_err());
    let pass = admit(&server, named("one"));
    assert!(connect(&socket, pass.key()).await.is_ok());
    drop(server);
    assert!(!socket.exists());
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
        let mut stream = UnixStream::connect(pass.socket()).await.unwrap();
        // The server may hang up before it has read everything.
        let _ = stream.write_all(&first).await;
        let mut answer = Vec::new();
        let read = stream.read_to_end(&mut answer);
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
    let mut stream = UnixStream::connect(pass.socket()).await.unwrap();
    let hello = format!(
        "{{\"kind\":\"hello\",\"version\":1,\"key\":\"{}\"}}\n{}\n",
        pass.key(),
        r#"{"kind":"call","id":7,"call":{"tool":"list_targets","arguments":{}}}"#
    );
    stream.write_all(hello.as_bytes()).await.unwrap();
    let mut seen = String::new();
    while seen.lines().count() < 2 || !seen.ends_with('\n') {
        let mut part = [0u8; 512];
        let read = stream.read(&mut part).await.unwrap();
        seen.push_str(std::str::from_utf8(&part[..read]).unwrap());
    }
    assert_eq!(
        seen,
        "{\"kind\":\"welcome\"}\n{\"kind\":\"answer\",\"id\":7,\"text\":\"one\"}\n"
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
