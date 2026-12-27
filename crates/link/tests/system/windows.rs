use mirno_contracts::defaults;
use mirno_link::{Client, ConnectError};
use std::{path::Path, process::Command, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::windows::named_pipe::ServerOptions,
};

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
    icacls(folder, &["/grant", "*S-1-1-0:(OI)(CI)F"]);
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
        let heard = tokio::time::timeout(Duration::from_secs(5), listening).await;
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
