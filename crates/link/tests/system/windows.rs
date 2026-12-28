use mirno_contracts::defaults;
use mirno_link::{Client, ConnectError, LinkServer};
use std::{
    fs::File,
    io::{Read, Write},
    path::Path,
    process::Command,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::ServerOptions,
};

const PATIENCE: Duration = Duration::from_secs(5);

fn icacls(path: &Path, arguments: &[&str]) -> String {
    let output = Command::new("icacls.exe")
        .arg(path)
        .args(arguments)
        .output()
        .unwrap();
    assert!(output.status.success());
    String::from_utf8_lossy(&output.stdout).into_owned()
}

/// Everyone, by the number that is the same in every language.
pub fn open_to_others(folder: &Path) {
    let rights = if folder.is_dir() {
        "*S-1-1-0:(OI)(CI)F"
    } else {
        "*S-1-1-0:F"
    };
    icacls(folder, &["/grant", rights]);
}

/// One entry, which is for this user.
pub fn assert_private(path: &Path) {
    let printed = icacls(path, &[]);
    let entries: Vec<_> = printed.lines().filter(|line| line.contains(":(")).collect();
    let user = std::env::var("USERNAME").unwrap().to_lowercase();
    assert_eq!(entries.len(), 1, "{printed}");
    assert!(entries[0].to_lowercase().contains(&format!(r"\{user}:(")));
    assert!(entries[0].ends_with("(F)"), "{printed}");
}

/// A junction. Every user can make one, which is not so for other links.
pub fn link_to(folder: &Path, link: &Path) {
    let made = Command::new("cmd.exe")
        .args(["/c", "mklink", "/J"])
        .args([link, folder])
        .output();
    assert!(made.unwrap().status.success());
}

/// The file of a Mirno that was ended without a chance to clean up.
pub async fn leave_behind(socket: &Path) {
    std::fs::write(socket, door("left", "x")).unwrap();
}

fn door(name: &str, proof: &str) -> String {
    serde_json::json!({ "pipe": format!(r"\\.\pipe\mirno-{name}"), "proof": proof }).to_string()
}

/// Someone waits under the name that a Mirno left behind. A new one starts all the same.
#[tokio::test]
async fn a_name_that_was_taken_keeps_nobody_from_starting() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join(&defaults().link.folder);
    std::fs::create_dir(&folder).unwrap();
    let socket = folder.join(&defaults().link.socket);
    let name = format!("taken{}", std::process::id());
    std::fs::write(&socket, door(&name, "the proof")).unwrap();
    open_to_others(&socket);
    let mut taker = ServerOptions::new()
        .create(format!(r"\\.\pipe\mirno-{name}"))
        .unwrap();
    tokio::spawn(async move {
        taker.connect().await.unwrap();
        taker.write_all(b"{\"proof\":\"a guess\"}\n").await.unwrap();
        std::future::pending::<()>().await;
    });
    let _server = LinkServer::start(dir.path(), defaults()).await.unwrap();
    assert_private(&socket);
    assert!(!std::fs::read_to_string(&socket).unwrap().contains(&name));
}

/// Another program took the name after Mirno had ended. It can only guess the proof.
#[tokio::test]
async fn an_impostor_gets_no_key() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("mirno.sock");
    let name = format!("impostor{}", std::process::id());
    std::fs::write(&socket, door(&name, "the proof")).unwrap();
    for says in ["{\"proof\":\"a guess\"}\n", "{\"kind\":\"welcome\"}\n"] {
        let mut impostor = ServerOptions::new()
            .create(format!(r"\\.\pipe\mirno-{name}"))
            .unwrap();
        let listening = tokio::spawn(async move {
            impostor.connect().await.unwrap();
            impostor.write_all(says.as_bytes()).await.unwrap();
            let mut heard = Vec::new();
            let _ = impostor.read_to_end(&mut heard).await;
            heard
        });
        let refused = Client::connect(&socket, "the key", defaults()).await;
        assert!(matches!(refused, Err(ConnectError::NotRunning)));
        let heard = tokio::time::timeout(PATIENCE, listening).await;
        assert_eq!(heard.expect("hangs up").unwrap(), b"");
    }
}

/// A name on another computer would send this user's sign-in there.
#[tokio::test]
async fn only_a_pipe_of_mirno_on_this_computer_is_opened() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("mirno.sock");
    for pipe in [
        r"\\elsewhere\pipe\mirno-1",
        r"\\.\pipe\other",
        r"\\.\pipe\mirno-..\other",
        "",
    ] {
        let text = serde_json::json!({ "pipe": pipe, "proof": "x" }).to_string();
        std::fs::write(&socket, text).unwrap();
        let refused = Client::connect(&socket, "the key", defaults()).await;
        assert!(matches!(refused, Err(ConnectError::NotRunning)), "{pipe}");
    }
}

/// Opens the pipe, says something that ends the visit, and reads nothing. A pipe of Tokio would
/// read ahead by itself.
async fn deaf(socket: &Path) -> File {
    let door: serde_json::Value = serde_json::from_slice(&std::fs::read(socket).unwrap()).unwrap();
    let name = door["pipe"].as_str().unwrap();
    let opened = async {
        loop {
            match File::options().read(true).write(true).open(name) {
                Ok(pipe) => return pipe,
                Err(_) => tokio::time::sleep(Duration::from_millis(10)).await,
            }
        }
    };
    let mut pipe = tokio::time::timeout(PATIENCE, opened).await.unwrap();
    pipe.write_all(b"nonsense\n").unwrap();
    pipe
}

/// Windows can keep a pipe open until the other side has read everything. Someone who never does
/// would hold up the end of every connection after theirs.
#[tokio::test]
async fn a_caller_that_does_not_read_keeps_no_other_connection_open() {
    let dir = tempfile::tempdir().unwrap();
    let server = super::start(dir.path()).await;
    let pass = super::admit(&server, super::named("one"));
    let client = super::connect(pass.socket(), pass.key()).await.unwrap();
    let mut silent = deaf(pass.socket()).await;
    // Enough for Mirno to have ended that visit, so its pipe is the first to be closed.
    tokio::time::sleep(Duration::from_millis(500)).await;
    pass.end().await;
    let ended = async {
        while client.is_open() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    let ended = tokio::time::timeout(PATIENCE, ended).await;
    ended.expect("the connection of an ended key ends");

    // What was sent before the end can still be read after it.
    let reading = tokio::task::spawn_blocking(move || {
        let mut heard = Vec::new();
        silent.read_to_end(&mut heard).map(|_| heard)
    });
    let heard = tokio::time::timeout(PATIENCE, reading).await;
    let heard = heard.expect("its pipe is closed too").unwrap().unwrap();
    assert!(heard.starts_with(b"{\"proof\":"));
}

/// Making the folder private must not change what a link in it leads to.
#[tokio::test]
async fn a_link_in_the_folder_is_refused_and_not_followed() {
    let dir = tempfile::tempdir().unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let file = elsewhere.path().join("file.txt");
    std::fs::write(&file, "theirs").unwrap();
    open_to_others(elsewhere.path());
    open_to_others(&file);
    let before = [icacls(elsewhere.path(), &[]), icacls(&file, &[])];
    let folder = dir.path().join(&defaults().link.folder);
    std::fs::create_dir(&folder).unwrap();
    link_to(elsewhere.path(), &folder.join(&defaults().pairing.folder));

    assert!(LinkServer::start(dir.path(), defaults()).await.is_err());

    let after = [icacls(elsewhere.path(), &[]), icacls(&file, &[])];
    assert_eq!(before, after);
}
