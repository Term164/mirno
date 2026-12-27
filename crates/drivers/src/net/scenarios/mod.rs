//! What the transport does, shown against servers started inside the tests.

#[cfg(unix)]
mod agent;
mod host_key;
mod login;
#[cfg(unix)]
mod openssh;
mod route;
mod servers;
mod tls;
mod tunnel;

use super::{
    BoxedStream, Road,
    ssh::{AgentSocket, Settings},
    testkit::{
        keys::{self, Kind},
        ssh_server::{EchoServer, Spec, SshServer},
    },
};
use crate::{Credentials, DriverError, ServerEndpoint, SshAuth, SshTunnel, TlsPolicy};
use russh::keys::PublicKey;
use std::{path::PathBuf, time::Duration};
use tempfile::TempDir;

/// One stream on a road of its own.
pub(super) async fn open_stream(
    server: &ServerEndpoint,
    credentials: &Credentials,
) -> Result<BoxedStream, DriverError> {
    Road::new(server, credentials)?.open().await
}

pub(super) const USER: &str = "tester";

/// Waits short enough for a test and long enough for a loaded machine.
pub(super) fn quick() -> Settings {
    Settings {
        agent: AgentSocket::missing(),
        connect: Duration::from_secs(3),
        handshake: Duration::from_secs(4),
        auth: Duration::from_secs(4),
        channel: Duration::from_secs(4),
        keepalive: Duration::from_millis(200),
        keepalive_max: 2,
    }
}

pub(super) fn endpoint(host: &str, port: u16, ssh: Option<SshTunnel>) -> ServerEndpoint {
    ServerEndpoint {
        host: host.to_owned(),
        port,
        database: "db".to_owned(),
        schema: None,
        user: "reader".to_owned(),
        tls: TlsPolicy::LoopbackOnly,
        ssh,
    }
}

pub(super) fn tunnel(port: u16, host_key: &str, auth: SshAuth) -> SshTunnel {
    SshTunnel {
        host: "127.0.0.1".to_owned(),
        port,
        user: USER.to_owned(),
        host_key: host_key.to_owned(),
        auth,
    }
}

pub(super) fn key_file(path: &std::path::Path) -> SshAuth {
    SshAuth::KeyFile {
        path: path.to_owned(),
    }
}

/// One SSH server with host keys of the kinds asked for, one authorized login key, and an echo
/// server behind it.
pub(super) struct Fixture {
    pub(super) dir: TempDir,
    pub(super) echo: EchoServer,
    pub(super) server: SshServer,
    pub(super) user_key: PathBuf,
    pub(super) user_public: PublicKey,
    /// The host keys, in the order given, with the public half each.
    pub(super) host_keys: Vec<(Kind, PublicKey)>,
}

impl Fixture {
    pub(super) async fn start(host_kinds: &[Kind]) -> Self {
        Self::start_with(host_kinds, Kind::Ed25519, None).await
    }

    pub(super) async fn start_with(
        host_kinds: &[Kind],
        user_kind: Kind,
        cut_after: Option<usize>,
    ) -> Self {
        let dir = tempfile::tempdir().expect("a temp dir");
        let echo = EchoServer::start().await;
        let mut host_keys = Vec::new();
        let mut private = Vec::new();
        for (index, kind) in host_kinds.iter().enumerate() {
            let path = keys::generate(dir.path(), &format!("host{index}"), *kind, "", None);
            private.push(keys::private(&path, None));
            host_keys.push((*kind, keys::public(&path)));
        }
        let user_key = keys::generate(dir.path(), "user", user_kind, "", None);
        let user_public = keys::public(&user_key);
        let server = SshServer::start(Spec {
            host_keys: private,
            authorized: vec![user_public.clone()],
            user: USER.to_owned(),
            allowed_ports: vec![echo.address.port()],
            cut_after,
            ..Spec::default()
        })
        .await;
        Self {
            dir,
            echo,
            server,
            user_key,
            user_public,
            host_keys,
        }
    }

    pub(super) fn pin(&self, index: usize) -> String {
        keys::fingerprint_of(&self.host_keys[index].1)
    }

    /// An endpoint for the echo server, reached through this SSH server with the user's key.
    pub(super) fn endpoint(&self, pin: &str) -> ServerEndpoint {
        endpoint(
            "127.0.0.1",
            self.echo.address.port(),
            Some(tunnel(self.server.port, pin, key_file(&self.user_key))),
        )
    }
}
