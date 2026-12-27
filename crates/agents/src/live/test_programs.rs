//! Small programs for the tests, and whether one is running.
#![allow(clippy::unwrap_used)]

use std::{ffi::OsString, path::PathBuf, process::Command};

/// Whether a program ends soon. The system takes a moment to clear one away.
pub(super) async fn ends(pid: &str) -> bool {
    for _ in 0..500 {
        if !is_running(pid) {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    false
}

/// A script and the shell that runs it: `sh`, or PowerShell on Windows.
pub(super) struct Shell {
    pub program: PathBuf,
    pub arguments: Vec<OsString>,
    pub search: Vec<PathBuf>,
}

#[cfg(unix)]
pub(super) fn shell(script: &str) -> Shell {
    Shell {
        program: "/bin/sh".into(),
        arguments: vec!["-c".into(), script.into()],
        search: vec!["/usr/bin".into(), "/bin".into()],
    }
}

#[cfg(windows)]
fn system_folder() -> PathBuf {
    PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32")
}

#[cfg(windows)]
pub(super) fn shell(script: &str) -> Shell {
    let system = system_folder();
    Shell {
        program: system.join(r"WindowsPowerShell\v1.0\powershell.exe"),
        arguments: ["-NoProfile", "-NonInteractive", "-Command", script]
            .map(OsString::from)
            .to_vec(),
        search: vec![system],
    }
}

#[cfg(unix)]
pub(super) fn is_running(pid: &str) -> bool {
    use std::process::Stdio;
    Command::new("/bin/kill")
        .args(["-0", pid.trim()])
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

#[cfg(windows)]
pub(super) fn is_running(pid: &str) -> bool {
    let only = format!("PID eq {}", pid.trim());
    let listed = Command::new(system_folder().join("tasklist.exe"))
        .args(["/fi", &only, "/nh", "/fo", "csv"])
        .output()
        .unwrap();
    String::from_utf8_lossy(&listed.stdout).contains(&format!("\"{}\"", pid.trim()))
}
