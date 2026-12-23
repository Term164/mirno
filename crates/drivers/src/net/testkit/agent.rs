//! A real `ssh-agent`, started by the test with its own socket and stopped with it. Only the
//! process the test started is ever stopped, and the user's own agent is never touched.

use std::{
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tokio::process::{Child, Command};

pub(in crate::net) struct Agent {
    pub(in crate::net) socket: PathBuf,
    _dir: TempDir,
    _child: Child,
}

impl Agent {
    pub(in crate::net) async fn start() -> Self {
        let dir = tempfile::tempdir().expect("a temp dir");
        let socket = dir.path().join("agent.sock");
        let child = Command::new("ssh-agent")
            .args(["-D", "-a"])
            .arg(&socket)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("ssh-agent must be installed");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !socket.exists() {
            assert!(Instant::now() < deadline, "the agent did not start");
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        Self {
            socket,
            _dir: dir,
            _child: child,
        }
    }

    pub(in crate::net) async fn add(&self, key: &Path) {
        let status = Command::new("ssh-add")
            .arg(key)
            .env("SSH_AUTH_SOCK", &self.socket)
            .env_remove("SSH_ASKPASS")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .await
            .expect("ssh-add must be installed");
        assert!(status.success(), "ssh-add failed");
    }
}
