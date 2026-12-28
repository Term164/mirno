//! Where a connection goes and how it is protected. Nothing here holds a secret; see [`Credentials`].

use crate::{limits::CONNECT_TIMEOUT_MS, net::longest};
use std::{fmt, path::PathBuf, time::Duration};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    Sqlite { path: PathBuf },
    Postgres(ServerEndpoint),
    Mysql(ServerEndpoint),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerEndpoint {
    /// As the database server knows itself. Behind a tunnel this is resolved on the SSH host.
    pub host: String,
    pub port: u16,
    pub database: String,
    /// The schema unqualified names resolve to. PostgreSQL only; MySQL uses the database.
    pub schema: Option<String>,
    pub user: String,
    pub tls: TlsPolicy,
    pub ssh: Option<SshTunnel>,
}

/// The longest that opening a session or a writer can take when every part of it uses the time it
/// has. A caller that stops earlier hides which part was slow.
#[must_use]
pub fn connect_limit(endpoint: &Endpoint) -> Duration {
    // Signing in, and what is asked about the server and the account after that.
    let login = Duration::from_millis(CONNECT_TIMEOUT_MS) * 2;
    match endpoint {
        Endpoint::Sqlite { .. } => login,
        Endpoint::Postgres(server) => longest(server) + login,
        // The second connection cancels what the first one runs.
        Endpoint::Mysql(server) => (longest(server) + login) * 2,
    }
}

impl Endpoint {
    /// The same place for another account. A file has no accounts and stays as it is.
    #[must_use]
    pub fn for_user(&self, user: &str) -> Self {
        let mut endpoint = self.clone();
        match &mut endpoint {
            Self::Sqlite { .. } => {}
            Self::Postgres(server) | Self::Mysql(server) => user.clone_into(&mut server.user),
        }
        endpoint
    }
}

/// There is no "encrypt but do not verify" choice, because it looks safe and is not.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TlsPolicy {
    /// Encrypts, and verifies the certificate chain and the host name in [`ServerEndpoint::host`].
    /// `ca_file` replaces the public certificate authorities with the ones in a PEM file.
    Verify { ca_file: Option<PathBuf> },
    /// No encryption. Refused unless the traffic stays on one machine: a loopback host, reached
    /// directly or from the SSH host at the end of a tunnel.
    LoopbackOnly,
    /// No encryption, wherever the server is. A person chose it for a server that offers none.
    /// The password itself is still never sent, neither as plain text nor for a key that the network
    /// hands in. What a login does send can be used to guess a weak one.
    Unencrypted,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SshTunnel {
    pub host: String,
    pub port: u16,
    pub user: String,
    /// The pinned host key fingerprint, as `SHA256:<base64>`. A different key ends the connection.
    pub host_key: String,
    pub auth: SshAuth,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SshAuth {
    /// Keys held by the running SSH agent.
    Agent,
    /// A private key file. Its passphrase, if any, is in [`Credentials`].
    KeyFile { path: PathBuf },
}

/// Text that is never printed. `Debug` shows a placeholder and there is no `Display`.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    #[must_use]
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    /// Hands out the value. Call it only where the value enters a connection attempt.
    #[must_use]
    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(hidden)")
    }
}

/// Secrets for one connection attempt. Empty for SQLite.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Credentials {
    pub password: Option<Secret>,
    pub ssh_passphrase: Option<Secret>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_never_shows_a_secret() {
        let credentials = Credentials {
            password: Some(Secret::new("SENTINEL-PASSWORD")),
            ssh_passphrase: Some(Secret::new("SENTINEL-PASSPHRASE")),
        };
        assert!(!format!("{credentials:?}").contains("SENTINEL"));
    }

    #[test]
    fn a_tunnel_gets_the_time_of_its_login_on_top_of_that_of_the_database() {
        let direct = ServerEndpoint {
            host: "db.example".to_owned(),
            port: 5432,
            database: "app".to_owned(),
            schema: None,
            user: "reader".to_owned(),
            tls: TlsPolicy::Verify { ca_file: None },
            ssh: None,
        };
        let mut tunnelled = direct.clone();
        tunnelled.ssh = Some(SshTunnel {
            host: "jump.example".to_owned(),
            port: 22,
            user: "tester".to_owned(),
            host_key: String::new(),
            auth: SshAuth::Agent,
        });
        for through in [Endpoint::Postgres, Endpoint::Mysql] {
            let more = connect_limit(&through(tunnelled.clone()))
                - connect_limit(&through(direct.clone()));
            assert!(more >= Duration::from_secs(20), "{more:?}");
        }
    }
}
