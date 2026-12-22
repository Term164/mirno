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
    Error as SshError,
    client::{Config, connect_stream},
    keys::ssh_key::Fingerprint,
};
use std::{
    sync::{Arc, PoisonError},
    time::Duration,
};

/// Waits and the agent's address. The defaults are the limits; a test shortens them.
#[derive(Debug, Clone)]
pub(super) struct Settings {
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

/// How one attempt to reach the host key ended.
enum Attempt {
    Connected(SessionGuard),
    /// The host presented another key than the pinned one.
    Refused(Seen),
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
    let (handler, seen) = HostKeyHandler::new(expected);
    match connect_stream(config(kinds, settings), socket, handler).await {
        Ok(handle) => Attempt::Connected(SessionGuard::new(handle)),
        // The handler refuses a key by returning false, which russh reports as an error.
        Err(error) => match take_seen(&seen) {
            Some(seen) if !seen.matched => Attempt::Refused(seen),
            _ => Attempt::Failed(failure::ssh_protocol(&error)),
        },
    }
}

/// Connects to the SSH host and checks its key against the pin.
///
/// A server may hold keys of several types and shows the first one Mirno asks for. If that one
/// is not the pin, the others are asked for in turn, so a pin taken from another key type of the
/// same host still matches. Only when no key of the host matches is the key called changed.
async fn connect_pinned(
    tunnel: &SshTunnel,
    pin: &Fingerprint,
    settings: &Settings,
) -> Result<SessionGuard, DriverError> {
    let attempts = async {
        let mut kinds: Vec<KeyKind> = KeyKind::ALL.to_vec();
        let shown = match attempt(&tunnel.host, tunnel.port, &kinds, Some(*pin), settings).await {
            Attempt::Connected(session) => return Ok(session),
            Attempt::Failed(error) => return Err(error),
            Attempt::Refused(seen) => seen,
        };
        // The first mismatch names the type the server prefers. Try each other type alone.
        kinds.retain(|kind| *kind != shown.kind);
        for kind in kinds {
            match attempt(&tunnel.host, tunnel.port, &[kind], Some(*pin), settings).await {
                Attempt::Connected(session) => return Ok(session),
                // The host has a key of this type, and it is not the pin either.
                Attempt::Refused(_) => {}
                // The host has no key of this type.
                Attempt::Failed(_) => {}
            }
        }
        Err(failure::host_key_changed())
    };
    tokio::time::timeout(settings.handshake, attempts)
        .await
        .map_err(|_| failure::timed_out(Hop::SshHost))?
}

/// Reads the host key a server presents, then disconnects without logging in. Use it to show a
/// person the fingerprint before they pin it.
///
/// # Errors
/// Returns the reason when the host cannot be reached or does not speak SSH.
pub async fn probe_host_key(host: &str, port: u16) -> Result<HostKey, DriverError> {
    probe_with(host, port, &Settings::from_environment()).await
}

pub(super) async fn probe_with(
    host: &str,
    port: u16,
    settings: &Settings,
) -> Result<HostKey, DriverError> {
    let probing = async {
        match attempt(host, port, &KeyKind::ALL, None, settings).await {
            Attempt::Refused(seen) => Ok(seen.key),
            Attempt::Connected(_) => Err(failure::ssh_protocol(&SshError::Inconsistent)),
            Attempt::Failed(error) => Err(error),
        }
    };
    tokio::time::timeout(settings.handshake, probing)
        .await
        .map_err(|_| failure::timed_out(Hop::SshHost))?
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
    let pin = parse_pin(&tunnel.host_key)?;
    let mut session = connect_pinned(tunnel, &pin, settings).await?;
    auth::authenticate(
        &mut session,
        tunnel,
        credentials,
        settings.agent.clone(),
        settings.auth,
    )
    .await?;
    let host = server.host.trim_start_matches('[').trim_end_matches(']');
    let opening = async {
        let handle = session
            .handle()
            .ok_or_else(|| failure::dropped(Hop::SshHost))?;
        handle
            .channel_open_direct_tcpip(host, u32::from(server.port), "127.0.0.1", 0)
            .await
            .map_err(|error| match error {
                SshError::ChannelOpenFailure(_) => failure::ssh_cannot_reach_server(),
                other => failure::ssh_protocol(&other),
            })
    };
    let channel = tokio::time::timeout(settings.channel, opening)
        .await
        .map_err(|_| failure::timed_out(Hop::SshHost))??;
    Ok(TunnelStream::new(channel.into_stream(), session))
}
