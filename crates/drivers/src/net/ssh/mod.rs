//! SSH tunnels with a pinned host key.
//!
//! The order of events is fixed: connect, read the host key, compare it with the pin, and only
//! then authenticate. A key that does not match ends the connection before anything about the
//! person is sent.

mod auth;
mod handler;

#[cfg(test)]
pub(crate) use auth::AgentSocket;
pub use handler::HostKey;
pub(crate) use handler::HostKeyHandler;

use super::{
    bare_host,
    failure::{self, Hop},
    limits::{
        SSH_AUTH_TIMEOUT, SSH_CHANNEL_QUEUE, SSH_CHANNEL_TIMEOUT, SSH_HANDSHAKE_TIMEOUT,
        SSH_KEEPALIVE_INTERVAL, SSH_KEEPALIVE_MAX_MISSED, SSH_PACKET_BYTES, SSH_WINDOW_BYTES,
        TCP_CONNECT_TIMEOUT,
    },
    stream::{SessionGuard, TunnelStream},
    tcp,
};
use crate::{Credentials, DriverError, ServerEndpoint, SshTunnel};
use handler::{KeyKind, Seen, SharedSeen, parse_pin, preferred};
use russh::{
    AlgorithmKind, Error as SshError,
    client::{Config, connect_stream},
    keys::ssh_key::Fingerprint,
};
use std::{
    sync::{Arc, PoisonError},
    time::Duration,
};
use tokio::net::TcpStream;

/// Waits and the agent's address. The defaults are the limits; a test shortens them.
#[derive(Debug, Clone)]
pub(crate) struct Settings {
    pub(super) agent: auth::AgentSocket,
    pub(super) connect: Duration,
    pub(super) handshake: Duration,
    pub(super) auth: Duration,
    pub(super) channel: Duration,
    pub(super) keepalive: Duration,
    pub(super) keepalive_max: usize,
}

impl Settings {
    pub(super) fn from_environment() -> Self {
        Self {
            agent: auth::AgentSocket::from_environment(),
            connect: TCP_CONNECT_TIMEOUT,
            handshake: SSH_HANDSHAKE_TIMEOUT,
            auth: SSH_AUTH_TIMEOUT,
            channel: SSH_CHANNEL_TIMEOUT,
            keepalive: SSH_KEEPALIVE_INTERVAL,
            keepalive_max: SSH_KEEPALIVE_MAX_MISSED,
        }
    }
}

fn config(kinds: &[KeyKind], settings: &Settings) -> Arc<Config> {
    Arc::new(Config {
        window_size: SSH_WINDOW_BYTES,
        maximum_packet_size: SSH_PACKET_BYTES,
        channel_buffer_size: SSH_CHANNEL_QUEUE,
        preferred: preferred(kinds),
        inactivity_timeout: None,
        keepalive_interval: Some(settings.keepalive),
        keepalive_max: settings.keepalive_max,
        nodelay: true,
        ..Config::default()
    })
}

fn take_seen(seen: &SharedSeen) -> Option<Seen> {
    seen.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// Hangs up unless the handshake was completed. The SSH library reads from the socket in a task of
/// its own, which would go on for a host that stalled and was given up.
struct HangUp(Option<std::net::TcpStream>);

impl HangUp {
    fn on(socket: TcpStream) -> std::io::Result<(TcpStream, Self)> {
        let socket = socket.into_std()?;
        let line = socket.try_clone()?;
        Ok((TcpStream::from_std(socket)?, Self(Some(line))))
    }

    fn completed(mut self) {
        self.0 = None;
    }
}

impl Drop for HangUp {
    fn drop(&mut self) {
        if let Some(line) = &self.0 {
            // It fails when the other side was first, which is as good.
            let _ = line.shutdown(std::net::Shutdown::Both);
        }
    }
}

/// How one attempt to reach the host key ended.
enum Attempt {
    /// The host presented the pinned key.
    Connected(SessionGuard, HostKey),
    /// The host presented another key than the pinned one.
    Refused(Seen),
    /// The host has no key of the types asked for.
    NoSuchKey,
    Failed(DriverError),
}

async fn attempt(
    host: &str,
    port: u16,
    kinds: &[KeyKind],
    expected: Option<Fingerprint>,
    settings: &Settings,
) -> Attempt {
    let socket = match tcp::connect(
        host,
        port,
        Hop::SshHost,
        settings.connect,
        tcp::Reach::Anywhere,
    )
    .await
    {
        Ok(socket) => socket,
        Err(error) => return Attempt::Failed(error),
    };
    let (socket, hang_up) = match HangUp::on(socket) {
        Ok(parts) => parts,
        Err(error) => return Attempt::Failed(failure::io_failure(&error, Hop::SshHost)),
    };
    let (handler, seen) = HostKeyHandler::new(expected);
    match connect_stream(config(kinds, settings), socket, handler).await {
        Ok(handle) => {
            hang_up.completed();
            let session = SessionGuard::new(handle);
            match take_seen(&seen) {
                Some(seen) => Attempt::Connected(session, seen.key),
                None => Attempt::Failed(failure::ssh_protocol(&SshError::Inconsistent)),
            }
        }
        // The handler refuses a key by returning false, which russh reports as an error.
        Err(error) => match take_seen(&seen) {
            Some(seen) if !seen.matched => Attempt::Refused(seen),
            _ if is_no_such_key(&error) => Attempt::NoSuchKey,
            _ => Attempt::Failed(failure::ssh_protocol(&error)),
        },
    }
}

fn is_no_such_key(error: &SshError) -> bool {
    matches!(
        error,
        SshError::NoCommonAlgo {
            kind: AlgorithmKind::Key,
            ..
        }
    )
}

/// What a host answers to someone who knows one of its keys.
enum Presented {
    Pinned(SessionGuard, HostKey),
    /// None of its keys is the pinned one. This is the first it shows.
    Other(HostKey),
}

/// Connects to the SSH host and looks for the pinned key.
///
/// A server may hold keys of several types and shows the first one Mirno asks for. If that one
/// is not the pin, the others are asked for in turn, so a pin taken from another key type of the
/// same host still matches. Only when the host has shown all of them is the pin not among them: a
/// host that hangs up in between has said nothing about its other keys.
async fn present(
    host: &str,
    port: u16,
    pin: Option<Fingerprint>,
    settings: &Settings,
) -> Result<Presented, DriverError> {
    let attempts = async {
        let no_key = || failure::ssh_protocol(&SshError::UnknownAlgo);
        let shown = match attempt(host, port, &KeyKind::ALL, pin, settings).await {
            Attempt::Connected(session, key) => return Ok(Presented::Pinned(session, key)),
            Attempt::NoSuchKey => return Err(no_key()),
            Attempt::Failed(error) => return Err(error),
            Attempt::Refused(seen) => seen,
        };
        if pin.is_some() {
            // The first answer names the type the host prefers. Ask for each other type alone.
            for kind in KeyKind::ALL.into_iter().filter(|kind| *kind != shown.kind) {
                match attempt(host, port, &[kind], pin, settings).await {
                    Attempt::Connected(session, key) => {
                        return Ok(Presented::Pinned(session, key));
                    }
                    Attempt::Refused(_) | Attempt::NoSuchKey => {}
                    Attempt::Failed(error) => return Err(error),
                }
            }
        }
        Ok(Presented::Other(shown.key))
    };
    tokio::time::timeout(settings.handshake, attempts)
        .await
        .map_err(|_| failure::timed_out(Hop::SshHost))?
}

/// Reads the host key a server presents, then disconnects without logging in. Use it to show a
/// person the fingerprint before they pin it.
///
/// A host can have several keys. With `pinned`, the answer is that key when it is one of them, by
/// the same rule as for a connection.
///
/// # Errors
/// Returns the reason when the host cannot be reached or does not speak SSH.
pub async fn probe_host_key(
    host: &str,
    port: u16,
    pinned: Option<&str>,
) -> Result<HostKey, DriverError> {
    probe_with(host, port, pinned, &Settings::from_environment()).await
}

pub(super) async fn probe_with(
    host: &str,
    port: u16,
    pinned: Option<&str>,
    settings: &Settings,
) -> Result<HostKey, DriverError> {
    let pin = pinned.map(parse_pin).transpose()?;
    match present(host, port, pin, settings).await? {
        Presented::Pinned(_, key) | Presented::Other(key) => Ok(key),
    }
}

/// An authenticated SSH channel to `server.host:server.port` as the SSH host sees it.
pub(super) async fn open_tunnel(
    server: &ServerEndpoint,
    tunnel: &SshTunnel,
    credentials: &Credentials,
) -> Result<TunnelStream, DriverError> {
    open_tunnel_with(server, tunnel, credentials, &Settings::from_environment()).await
}

pub(super) async fn open_tunnel_with(
    server: &ServerEndpoint,
    tunnel: &SshTunnel,
    credentials: &Credentials,
    settings: &Settings,
) -> Result<TunnelStream, DriverError> {
    let session = log_in(tunnel, credentials, settings).await?;
    open_channel(Arc::new(session), server, settings).await
}

/// Logs in to the SSH host, after its key was the pinned one.
pub(super) async fn log_in(
    tunnel: &SshTunnel,
    credentials: &Credentials,
    settings: &Settings,
) -> Result<SessionGuard, DriverError> {
    let pin = parse_pin(&tunnel.host_key)?;
    let mut session = match present(&tunnel.host, tunnel.port, Some(pin), settings).await? {
        Presented::Pinned(session, _) => session,
        Presented::Other(_) => return Err(failure::host_key_changed()),
    };
    auth::authenticate(
        &mut session,
        tunnel,
        credentials,
        settings.agent.clone(),
        settings.auth,
    )
    .await?;
    Ok(session)
}

/// What the SSH host is asked to connect to, in this order. It could resolve `localhost` to another
/// machine, and then less protection than that way needs would be in place. So the name is never
/// sent, only the addresses it stands for.
fn targets(host: &str) -> Vec<&str> {
    if host.eq_ignore_ascii_case("localhost") {
        vec!["127.0.0.1", "::1"]
    } else {
        vec![bare_host(host)]
    }
}

/// A channel to the database inside a session that is logged in.
pub(super) async fn open_channel(
    session: Arc<SessionGuard>,
    server: &ServerEndpoint,
    settings: &Settings,
) -> Result<TunnelStream, DriverError> {
    let port = u32::from(server.port);
    let opening = async {
        let handle = session
            .handle()
            .ok_or_else(|| failure::dropped(Hop::SshHost))?;
        for host in targets(&server.host) {
            match handle
                .channel_open_direct_tcpip(host, port, "127.0.0.1", 0)
                .await
            {
                Ok(channel) => return Ok(channel),
                Err(SshError::ChannelOpenFailure(_)) => {}
                Err(other) => return Err(failure::ssh_protocol(&other)),
            }
        }
        Err(failure::ssh_cannot_reach_server())
    };
    let channel = tokio::time::timeout(settings.channel, opening)
        .await
        .map_err(|_| failure::timed_out(Hop::SshHost))??;
    Ok(TunnelStream::new(channel.into_stream(), session))
}
