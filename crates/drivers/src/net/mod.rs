//! The road to a server: which transports are allowed, TLS and SSH tunnels.
//!
//! A driver calls [`check`] first, then [`open_stream`] (or [`local_address`] when its client
//! library can only connect to an address), then wraps the stream in TLS with [`tls_config`] and
//! [`server_name`]. A failed handshake goes through [`tls_failure`] to be told in words.

// Remove this attribute when the PostgreSQL and MySQL drivers call the entry points below: it
// expects the dead code that exists only until then.
#![cfg_attr(
    not(test),
    expect(
        dead_code,
        unused_imports,
        reason = "the PostgreSQL and MySQL drivers are the callers"
    )
)]

mod failure;
mod limits;
mod peer;
mod route;
mod ssh;
mod stream;
mod tcp;
mod tls;

#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod scenarios;
#[cfg(test)]
#[allow(clippy::expect_used, reason = "tests fail by panicking")]
mod testkit;

use crate::{Credentials, DriverError, ServerEndpoint, TlsPolicy};
use mirno_contracts::ErrorCode;

pub use ssh::{HostKey, probe_host_key};

pub(crate) use failure::{tls_error, tls_failure};
pub(crate) use route::{LocalRoute, local_address};
pub(crate) use stream::BoxedStream;
pub(crate) use tls::{server_name, tls_config};

/// Raw TCP, or an SSH channel to `server.host:server.port` as the SSH host sees it.
///
/// The stream keeps the SSH session alive for as long as it lives. Dropping it closes everything.
///
/// # Errors
/// Returns the reason the server or the SSH host cannot be reached or does not accept the login.
pub(crate) async fn open_stream(
    server: &ServerEndpoint,
    credentials: &Credentials,
) -> Result<BoxedStream, DriverError> {
    check(server)?;
    match &server.ssh {
        Some(tunnel) => Ok(Box::new(
            ssh::open_tunnel(server, tunnel, credentials).await?,
        )),
        None => Ok(Box::new(
            tcp::connect(
                &server.host,
                server.port,
                failure::Hop::Server,
                limits::TCP_CONNECT_TIMEOUT,
            )
            .await?,
        )),
    }
}

/// True for `localhost` and literal loopback addresses. A name that merely resolves to loopback
/// does not count, because what it resolves to can change.
pub(crate) fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host
            .trim_start_matches('[')
            .trim_end_matches(']')
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// Refuses an endpoint whose traffic would cross a network unprotected.
pub(crate) fn check(server: &ServerEndpoint) -> Result<(), DriverError> {
    if server.tls == TlsPolicy::LoopbackOnly && !is_loopback(&server.host) {
        return Err(DriverError::new(
            ErrorCode::ConnectionFailed,
            "This server is on another machine, so the connection must be encrypted. Turn on TLS for it.",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_literal_loopback_hosts_may_skip_encryption() {
        for host in [
            "localhost",
            "LOCALHOST",
            "127.0.0.1",
            "127.8.8.8",
            "::1",
            "[::1]",
        ] {
            assert!(is_loopback(host), "{host}");
        }
        for host in [
            "",
            "db",
            "localhost.example.com",
            "10.0.0.1",
            "0.0.0.0",
            "127.0.0.1.nip.io",
        ] {
            assert!(!is_loopback(host), "{host}");
        }
    }
}
