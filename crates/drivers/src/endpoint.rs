//! Where a connection goes and how it is protected. Nothing here holds a secret; see [`Credentials`].

use std::{fmt, path::PathBuf};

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
}
