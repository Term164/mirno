//! The road to a server: which transports are allowed, TLS and SSH tunnels.
//!
//! A driver opens its streams with a [`Road`] (or asks for the [`local_address`] when its client
//! library can only connect to an address), then wraps the stream in TLS with [`tls_config`] and
//! [`server_name`]. A failed handshake goes through [`tls_failure`] to be told in words.

mod failure;
mod limits;
mod peer;
mod road;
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

use crate::{DriverError, ServerEndpoint, TlsPolicy};
use mirno_contracts::ErrorCode;

pub use ssh::{HostKey, probe_host_key};

pub(crate) use failure::{tls_error, tls_failure};
pub(crate) use road::{Road, longest};
pub(crate) use route::{LocalRoute, local_address};
pub(crate) use stream::BoxedStream;
pub(crate) use tls::{server_name, tls_config};

/// The host without the brackets that an IPv6 address may have been typed with.
pub(crate) fn bare_host(host: &str) -> &str {
    host.trim_start_matches('[').trim_end_matches(']')
}

/// True for `localhost` and literal loopback addresses. A name that merely resolves to loopback
/// does not count, because what it resolves to can change.
#[must_use]
pub fn is_loopback(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || bare_host(host)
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
