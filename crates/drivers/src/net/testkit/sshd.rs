//! A real OpenSSH server, unprivileged, on a random loopback port, with its own configuration,
//! host keys and authorized keys in a temporary directory. It never reads or writes anything of
//! the user's: not `~/.ssh`, not `known_hosts`, not the system's configuration or its server.

use super::keys::{self, Kind};
use std::{
    path::PathBuf,
    process::Stdio,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tokio::{
    net::{TcpListener, TcpStream},
    process::{Child, Command},
};

pub(in crate::net) const SSHD: &str = "/usr/sbin/sshd";

pub(in crate::net) struct Sshd {
    pub(in crate::net) port: u16,
    pub(in crate::net) user: String,
    pub(in crate::net) dir: TempDir,
    pub(in crate::net) user_key: PathBuf,
    _child: Child,
}

impl Sshd {
    /// Whether OpenSSH's server is installed. A test that needs it skips with a message when it
    /// is not, so a machine without it is not told that a database server failed.
    pub(in crate::net) fn installed() -> bool {
        std::path::Path::new(SSHD).exists()
    }

    /// Starts a server that lets the current user log in with a fresh key and forward to
    /// `forward_port` on loopback.
    pub(in crate::net) async fn start(forward_port: u16) -> Self {
        let dir = tempfile::tempdir().expect("a temp dir");
        let user = current_user();
        let kinds = [Kind::Ed25519, Kind::Ecdsa, Kind::Rsa];
        let host_keys: Vec<PathBuf> = kinds
            .iter()
            .enumerate()
            .map(|(index, kind)| {
                keys::generate(dir.path(), &format!("host{index}"), *kind, "", None)
            })
            .collect();
        let user_key = keys::generate(dir.path(), "user", Kind::Ed25519, "", None);
        let authorized = dir.path().join("authorized_keys");
        std::fs::copy(dir.path().join("user.pub"), &authorized).expect("copyable");

        // A free port: bind, note it, release it. Nothing else is expected to take it in between.
        let port = {
            let listener = TcpListener::bind("127.0.0.1:0").await.expect("a port");
            listener.local_addr().expect("an address").port()
        };
        let config = dir.path().join("sshd_config");
        let mut text = format!(
            "Port {port}\nListenAddress 127.0.0.1\nPidFile {pid}\nAuthorizedKeysFile {authorized}\n\
             PubkeyAuthentication yes\nPasswordAuthentication no\nKbdInteractiveAuthentication no\n\
             UsePAM no\nStrictModes no\nAllowTcpForwarding yes\nPermitOpen 127.0.0.1:{forward_port}\n\
             PermitTTY no\nLogLevel ERROR\nAllowUsers {user}\n",
            pid = dir.path().join("sshd.pid").display(),
            authorized = authorized.display(),
        );
        for path in &host_keys {
            text.push_str(&format!("HostKey {}\n", path.display()));
        }
        std::fs::write(&config, text).expect("writable");

        let child = Command::new(SSHD)
            .args(["-D", "-e", "-f"])
            .arg(&config)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .expect("sshd must be installed");
        let deadline = Instant::now() + Duration::from_secs(10);
        while TcpStream::connect(("127.0.0.1", port)).await.is_err() {
            assert!(Instant::now() < deadline, "sshd did not start");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        Self {
            port,
            user,
            dir,
            user_key,
            _child: child,
        }
    }
}

fn current_user() -> String {
    let output = std::process::Command::new("id")
        .arg("-un")
        .output()
        .expect("id must be installed");
    String::from_utf8(output.stdout)
        .expect("text")
        .trim()
        .to_owned()
}
