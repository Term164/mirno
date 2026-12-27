use mirno_link::KeyFile;
use std::{fs::Permissions, os::unix::fs::PermissionsExt, path::Path, time::Duration};
use tokio::net::UnixStream;

pub fn open_to_others(folder: &Path) {
    std::fs::set_permissions(folder, Permissions::from_mode(0o755)).unwrap();
}

pub fn assert_private(path: &Path) {
    let about = std::fs::metadata(path).unwrap();
    let mode = if about.is_dir() { 0o700 } else { 0o600 };
    assert_eq!(about.permissions().mode() & 0o777, mode);
}

pub fn link_to(folder: &Path, link: &Path) {
    std::os::unix::fs::symlink(folder, link).unwrap();
}

/// The socket of a Mirno that was ended without a chance to clean up.
pub async fn leave_behind(socket: &Path) {
    drop(std::os::unix::net::UnixListener::bind(socket).unwrap());
    // A program that another test starts at this moment holds a copy of it until it runs.
    let dead = async {
        while UnixStream::connect(socket).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), dead)
        .await
        .expect("nobody listens any more");
}

#[test]
fn a_pipe_is_not_read_as_a_key_file() {
    let dir = tempfile::tempdir().unwrap();
    let pipe = dir.path().join("pipe.json");
    let made = std::process::Command::new("mkfifo").arg(&pipe).status();
    assert!(made.unwrap().success());
    assert!(KeyFile::read(&pipe).is_err());
}
