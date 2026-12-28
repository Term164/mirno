//! Logging in: a key from the SSH agent or from a key file. No passwords, and the agent is
//! only asked to sign, never forwarded.

use super::super::{
    failure,
    limits::{AGENT_KEYS_MAX, KEY_FILE_MAX_BYTES},
    stream::SessionGuard,
};
use super::handler::HostKeyHandler;
use crate::{Credentials, DriverError, SshAuth, SshTunnel};
use russh::{
    client::{AuthResult, Handle},
    keys::{
        Algorithm, HashAlg, PrivateKey, PrivateKeyWithHashAlg, PublicKey, agent::AgentIdentity,
        agent::client::AgentClient, decode_secret_key,
    },
};
use std::{
    ffi::OsString,
    io::Read,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

pub(super) async fn authenticate(
    session: &mut SessionGuard,
    tunnel: &SshTunnel,
    credentials: &Credentials,
    agent: AgentSocket,
    wait: Duration,
) -> Result<(), DriverError> {
    let login = async {
        let handle = session
            .handle_mut()
            .ok_or_else(|| failure::dropped(failure::Hop::SshHost))?;
        match &tunnel.auth {
            SshAuth::Agent => with_agent(handle, &tunnel.user, agent).await,
            SshAuth::KeyFile { path } => {
                let passphrase = credentials
                    .ssh_passphrase
                    .as_ref()
                    .map(|secret| secret.expose().to_owned())
                    .filter(|text| !text.is_empty());
                with_key_file(handle, &tunnel.user, path, passphrase).await
            }
        }
    };
    tokio::time::timeout(wait, login)
        .await
        .map_err(|_| failure::timed_out(failure::Hop::SshHost))?
}

/// The best signature hash for an RSA key, as the server announced it. `None` when the server
/// takes only SHA-1, which is never used.
async fn rsa_hash(handle: &Handle<HostKeyHandler>) -> Result<Option<HashAlg>, DriverError> {
    match handle.best_supported_rsa_hash().await {
        Ok(Some(Some(hash))) => Ok(Some(hash)),
        Ok(Some(None)) => Ok(None),
        // A server that does not announce its algorithms: SHA-256 is the weakest RSA hash offered.
        Ok(None) => Ok(Some(HashAlg::Sha256)),
        Err(error) => Err(failure::ssh_protocol(&error)),
    }
}

fn outcome(result: AuthResult) -> Result<bool, DriverError> {
    match result {
        AuthResult::Success => Ok(true),
        AuthResult::Failure { .. } => Ok(false),
    }
}

// ---- key file -------------------------------------------------------------------------------

async fn with_key_file(
    handle: &mut Handle<HostKeyHandler>,
    user: &str,
    path: &Path,
    passphrase: Option<String>,
) -> Result<(), DriverError> {
    let key = load_key(path.to_owned(), passphrase).await?;
    let hash = if key.algorithm().is_rsa() {
        match rsa_hash(handle).await? {
            Some(hash) => Some(hash),
            None => return Err(failure::weak_signatures_only()),
        }
    } else {
        None
    };
    let result = handle
        .authenticate_publickey(user, PrivateKeyWithHashAlg::new(Arc::new(key), hash))
        .await
        .map_err(|error| failure::ssh_protocol(&error))?;
    if outcome(result)? {
        Ok(())
    } else {
        Err(failure::ssh_login_refused())
    }
}

/// Reads and decrypts a private key off the async threads: the key derivation is slow on purpose.
async fn load_key(path: PathBuf, passphrase: Option<String>) -> Result<PrivateKey, DriverError> {
    tokio::task::spawn_blocking(move || {
        let text = read_key_text(&path)?;
        decode_key(&text, passphrase.as_deref())
    })
    .await
    .map_err(|_| failure::key_file_unreadable())?
}

fn read_key_text(path: &Path) -> Result<String, DriverError> {
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(KEY_FILE_MAX_BYTES + 1).read_to_end(&mut bytes))
        .map_err(|_| failure::key_file_unreadable())?;
    if bytes.len() as u64 > KEY_FILE_MAX_BYTES {
        return Err(failure::key_file_unsupported());
    }
    String::from_utf8(bytes).map_err(|_| failure::key_file_unsupported())
}

fn decode_key(text: &str, passphrase: Option<&str>) -> Result<PrivateKey, DriverError> {
    use russh::keys::Error as KeyError;
    // PKCS#8 and PEM files that are encrypted fail to parse without a passphrase in a way that
    // does not say why, so the file's own header decides.
    let marked = is_marked_encrypted(text);
    match decode_secret_key(text, None) {
        Ok(key) => Ok(key),
        Err(KeyError::KeyIsEncrypted) => decrypt(text, passphrase),
        Err(_) if marked => decrypt(text, passphrase),
        Err(_) => Err(failure::key_file_unsupported()),
    }
}

fn decrypt(text: &str, passphrase: Option<&str>) -> Result<PrivateKey, DriverError> {
    // Said before a passphrase is asked for, because no passphrase would open it.
    if is_unreadable_encryption(text) {
        return Err(failure::key_encryption_unsupported());
    }
    match passphrase {
        None => Err(failure::passphrase_needed()),
        Some(passphrase) => {
            decode_secret_key(text, Some(passphrase)).map_err(|_| failure::passphrase_wrong())
        }
    }
}

fn is_marked_encrypted(text: &str) -> bool {
    text.lines().map(str::trim_start).any(|line| {
        line.starts_with("-----BEGIN ENCRYPTED PRIVATE KEY")
            || (line.starts_with("Proc-Type:") && line.contains("ENCRYPTED"))
    })
}

/// The PEM format before PKCS#8 names its encryption in a header. One of them can be read.
fn is_unreadable_encryption(text: &str) -> bool {
    let has = |start: &str| {
        text.lines()
            .any(|line| line.trim_start().starts_with(start))
    };
    has("DEK-Info:") && !(has("DEK-Info: AES-128-CBC,") && has("-----BEGIN RSA PRIVATE KEY-----"))
}

// ---- agent ----------------------------------------------------------------------------------

/// Where the agent listens. Read from the environment in one place, so a test can name its own.
#[derive(Debug, Clone)]
pub(crate) struct AgentSocket(Option<OsString>);

impl AgentSocket {
    pub(crate) fn from_environment() -> Self {
        Self(std::env::var_os("SSH_AUTH_SOCK").filter(|value| !value.is_empty()))
    }

    /// For the tests with an agent of their own, which need a Unix socket.
    #[cfg(all(test, unix))]
    pub(crate) fn at(path: impl Into<OsString>) -> Self {
        Self(Some(path.into()))
    }

    #[cfg(test)]
    pub(crate) fn missing() -> Self {
        Self(None)
    }

    #[cfg(unix)]
    async fn connect(&self) -> Result<AgentClient<tokio::net::UnixStream>, DriverError> {
        let path = self.0.as_ref().ok_or_else(failure::agent_not_running)?;
        AgentClient::connect_uds(path)
            .await
            .map_err(|_| failure::agent_not_running())
    }

    /// The OpenSSH agent for Windows listens on a named pipe. Pageant, PuTTY's agent, is not used.
    #[cfg(windows)]
    async fn connect(
        &self,
    ) -> Result<AgentClient<tokio::net::windows::named_pipe::NamedPipeClient>, DriverError> {
        let pipe = self
            .0
            .clone()
            .unwrap_or_else(|| OsString::from(r"\\.\pipe\openssh-ssh-agent"));
        AgentClient::connect_named_pipe(pipe)
            .await
            .map_err(|_| failure::agent_not_running())
    }
}

async fn with_agent(
    handle: &mut Handle<HostKeyHandler>,
    user: &str,
    socket: AgentSocket,
) -> Result<(), DriverError> {
    let mut agent = socket.connect().await?;
    let identities = agent
        .request_identities()
        .await
        .map_err(|_| failure::agent_failed())?;
    let mut keys: Vec<PublicKey> = identities
        .into_iter()
        .filter_map(|identity| match identity {
            AgentIdentity::PublicKey { key, .. } => Some(key),
            AgentIdentity::Certificate { .. } => None,
        })
        .filter(|key| {
            matches!(
                key.algorithm(),
                Algorithm::Ed25519 | Algorithm::Ecdsa { .. } | Algorithm::Rsa { .. }
            )
        })
        .collect();
    let held = keys.len();
    keys.truncate(AGENT_KEYS_MAX);
    if keys.is_empty() {
        return Err(failure::agent_has_no_keys());
    }
    let mut tried = false;
    for key in keys {
        let hash = if key.algorithm().is_rsa() {
            match rsa_hash(handle).await? {
                Some(hash) => Some(hash),
                None => continue,
            }
        } else {
            None
        };
        tried = true;
        match handle
            .authenticate_publickey_with(user, key, hash, &mut agent)
            .await
        {
            Ok(AuthResult::Success) => return Ok(()),
            Ok(AuthResult::Failure { .. }) | Err(russh::AgentAuthError::Key(_)) => {}
            Err(russh::AgentAuthError::Send(_)) => {
                return Err(failure::dropped(failure::Hop::SshHost));
            }
        }
    }
    if held > AGENT_KEYS_MAX {
        Err(failure::ssh_login_refused_after(AGENT_KEYS_MAX, held))
    } else if tried {
        Err(failure::ssh_login_refused())
    } else {
        Err(failure::weak_signatures_only())
    }
}
